---
title: Mixed-Signal Analog + Digital Flow — RustSchem, rusteda-ams, Virtual Abstracts & RustLayout
description: End-to-end pure-Rust mixed-signal IC flow uniting RustSchem v2, lock-step RustSpice + RustSim co-simulation (rusteda-ams), Tier 0–3 Virtual Analog Abstracts in RustROAD, and custom 3-PDK layout in RustLayout.
---

# Mixed-Signal Analog + Digital Flow

RustEDA provides a unified, pure-Rust, daemonless **analog + digital mixed-signal IC flow** spanning schematic capture (`RustSchem` v2), lock-step SPICE + HDL co-simulation (`rusteda-ams`), virtual-abstract digital P&R (`RustSys` + `RustROAD` + `RustSTA`), custom analog/RF layout (`RustLayout`), and bi-directional hash-based ECO synchronization (`rusteda sync` & `rusteda.focus.v1`) across **IHP SG13G2**, **SKY130A**, and **GF180MCU D**.

## Architectural Pillars

1. **Unified Mixed-Signal Schematic (`RustSchem` v2)**
   - Persistent `uid` identity and coordinate-invariant electrical digest (`elec_rev`) decoupled from visual `revision_sha256`.
   - Packed vector buses (`bus_ripper` taps, slicing, concatenation, reversible HDL-to-SPICE identifier escaping) and bounded per-bit ERC.
   - Live RTL symbol import (`rustsys inspect-interface` → `rustschem import-module` / `rustschem sync --source rtl`) preserving user artwork and custom pin offsets (`P95 = 112 ms` warm re-sync).
   - Clean-room Verilog-A header parsing + content-addressed `openvaf-r` `.osdi` compilation cache (`18.6 ms` warm cache hit) with multi-view `ViewConfig` resolution (`functional` / `transistor` / `timed` / `extracted`).

2. **Native Lock-Step Co-Simulation (`rusteda-ams`)**
   - Links `RustSpice::TransientSession` (with double-buffered OSDI tentative-step rollback verified to `≤ 1e-12 V`) and `RustSim::DigitalSession` inside one deterministic binary on an exact **1 fs** master timeline.
   - Supply-referenced **A2D**, **D2A**, and **Bidir** (tri-state / open-drain) Connect Modules tracking live `Vdd`/`Vss`, hysteresis, slew ramps (`tr`/`tf`), explicit 4-state `0/1/X/Z` propagation, supply-collapse & contention diagnostics, and bounded 64-iteration delta-cycle deadlock detection.
   - Safeguarded secant/bisection crossing localization achieving **`4 fs`** max error on smooth RC+Schmitt oracles (`≤ 10 fs` gate) and **`607 fs`** under production settings (`≤ 1 ps` gate), per-lane unequal-delay A2D bus merging at delivery time, dedicated bridge-harness overhead of **`3.82%`** idle (`≤ 5%`, zero-bridge baseline) and **`11.11%`** active coordination (`≤ 20%`, 1,000 crossings + 2,000 D2A transitions), **1,024** active bridge lanes (`9.3 ms`), **5.44M** digital transitions (`357.5 ms`), and **10/10 byte-identical** runs across `1/4/8` threads.

3. **Tier 0–3 Virtual Analog Abstracts (`rusteda.macro-abstract.v1`) & Custom Analog Layout (`RustLayout`)**
   - **Tier 0 Virtual (`rusteda abstract estimate`)**: Generates `CLASS BLOCK` Virtual LEF (`OBS` + pin cutouts), untimed `is_macro_cell` Liberty stub (`unconstrained (analog boundary)` — zero fabricated timing arcs), blackbox Verilog shell, and `gds_preview` with **zero drawn analog polygons**, supporting `explicit`, `density_table`, and 3-PDK `pcell_bbox` estimators.
   - **Tier 1 Contract (`rusteda abstract negotiate` / `rustroad pin-plan`)**: Locks track-aligned pin slots and boundary geometry directly from placed top-level connectivity (reducing pin HPWL by **28.6%–36.2%** across all three PDKs).
   - **Custom 3-PDK Layout (`RustLayout`)**: Editable `.rlayout` IR + library `GdsWriter` (0-DBU XOR round-trip, 512-step undo, GUI == CLI op log), clean-room 3-PDK PCell grids (**100% real `RustDRC` 0 violations + `RustRCX` recovery** across IHP SG13G2, SKY130A, and GF180MCU D), two-tier live DRC, non-destructive SDL ECO (68/68 unrelated shapes byte-identical), multi-layer A* router, and `rustlayout abstract-export` contract conformance (`conforming` vs `deviation`).
   - **Tier 2 Draft & Tier 3 Signoff (`rusteda abstract promote`)**: Attaches real GDSII, CDL, LEF conformance check, and revision-bound `RustDRC`, `RustLVS`, and strict-port `RustRCX` PEX evidence. Signoff GDS/DRC/LVS stages hard-block any `< Tier 3` macro with `RSCHEM_VIRTUAL_MACRO_UNRESOLVED` (exit 2); `--provisional` emits explicitly stamped `provisional.gds` previews only.

4. **Bi-Directional ECO Sync & Semantic Cross-Probing**
   - Revisioned `.rusteda/sync-lock.json` (`rusteda.sync.v1`) drives `rusteda sync` across Case A (`Schem → Layout`), Case B (`Layout → Schem` back-annotation & Tier 3 `extracted` view unlock), and Case C (`Schem/Layout ↔ RustROAD`).
   - Upgrading or iterating a conforming macro body leaves `interface_rev` unchanged, requiring **0 edits to `design.json`** and **0 P&R re-runs** (re-running GDS merge + DRC/LVS only).
   - Shared `rusteda.focus.v1` atomic channel connects `RustSchem`, `RustLayout`, and `RustEDA Studio` by semantic target (`Instance`, `Net`, `Pin`, `DrcMarker`, `LvsMismatch`, `TimingPath`) with `(origin, seq)` echo suppression.

## Five-Command Zero-Drawn-Analog to Signoff Flow

```sh
# 1. Import SV controller + Verilog-A comparator into a v2 mixed-signal schematic
rustschem import-module benchmarks/mixed_signal/bench_b_sar_adc/rtl/sar_ctrl.sv \
  --top sar_ctrl --sheet demo/adc.rschem --instance UCTRL
rustschem import-va benchmarks/mixed_signal/bench_b_sar_adc/va/sar_cmp.va \
  --spice benchmarks/mixed_signal/bench_b_sar_adc/spice/sar_cmp_ihp.sp \
  --sheet demo/adc.rschem --instance XCMP

# 2. Run lock-step mixed-signal co-simulation (`rusteda-ams`) & stacked Mixed Plot directly from RustSchem
rustschem sim benchmarks/mixed_signal/bench_b_sar_adc/cosim_functional.json \
  --backend rusteda-ams --out .work/sar_func
rustschem plot .work/sar_func/run.json --kind mixed \
  --trace 'v(vin)' --trace 'v(vdac)' --digital clk --digital eoc --bus dout \
  --x1 100n --x2 400n --out .work/sar_func/sar_mixed.png

# 3. Synthesize Tier 0 Virtual Abstract (0 drawn analog polygons) & negotiate Tier 1 pin contract
rusteda abstract estimate --master sar_analog --pdk ihp-sg13g2 \
  --spec benchmarks/mixed_signal/bench_b_sar_adc/sar_analog_spec.json \
  --out-dir abstracts/sar_analog
rusteda flow run --config design.json --output out --to pdn
rusteda abstract negotiate --abstract abstracts/sar_analog/abstract.json \
  --def out/artifacts/close_antenna/routed.def \
  --lef <tech.lef> --lef out/artifacts/prepare_inputs/cells.lef

# 4. Run full mixed-signal P&R with stamped provisional preview
rusteda sync --target road --design design.json --output out --provisional --apply

# 5. Promote real DRC/LVS/PEX-verified analog layout to Tier 3 Signoff (0 design.json edits, 0 P&R re-runs!)
rusteda abstract promote abstracts/sar_analog/abstract.json \
  --gds analog/sar_analog.gds --cdl analog/sar_analog.cdl --lef analog/sar_analog.lef --run-checks
rusteda sync --target road --design design.json --output out --apply
```

## Flagship Mixed-Signal Waveforms (Paper & Ink)

![Benchmark B: 8-Bit SAR ADC Mixed-Signal Waveform](benchmarks/sar-adc-mixed-waveform.png)

![Benchmark C: Digitally-Assisted LDO Load-Step Waveform](benchmarks/ldo-mixed-waveform.png)

## Verified Benchmark Summary

All 20 end-to-end G1–G8 qualification gates pass on real LLVM `--release` (`rustc 1.100.0`) binaries (see [mixed-signal-receipt.json](benchmarks/mixed-signal-receipt.json)):

| Benchmark | View / Scope | Measured Result | Gate |
| --- | --- | --- | :---: |
| **Bench A — RC + Schmitt FSM** | Smooth (`10 fs` tol) / Prod (`1 ps` tol) / 10× `[1,4,8]T` | **`4 fs`** max err · **`607 fs`** prod err · **10/10 byte-identical** (`4.22 ms` median) | PASS |
| **Bench B — 8-Bit SAR ADC** | Functional (SV + OpenVAF OSDI, 256 midpoint samples) | **`256 / 256` exact codes**, `0` missing, `max_code_error = 0` (`single_midpoint_per_code` scope¹) | PASS |
| **Bench B — 8-Bit SAR ADC** | Transistor (SV + IHP SG13G2 PSP103, 256 midpoint samples) | **`256 / 256` exact codes**, `0` missing, `max_code_error = 0` (`single_midpoint_per_code` scope¹) | PASS |
| **Bench B — 8-Bit SAR ADC** | Timed (Routed IHP Gates + SPEF→genuine Liberty NLDM SDF 3.0 + PSP103, formal SAT LEC `equivalent`) | Real Liberty cell `IOPATH` + RC `INTERCONNECT` delays, **`256 / 256` exact codes** (`max_code_error = 0`) | PASS |
| **Bench B — 8-Bit SAR ADC** | **Post-Layout Extracted PEX** (`RustLayout` 47-device GDS → `RustRCX` strict-15-port 2.5D PEX + Liberty SDF) | `68` PSP103 MOS + `4` MIM + `76` `rhigh` + `138.1 fF` gnd / `139.4 fF` cc (**`256 / 256` exact codes**) + 5/5 exact TICER `rcc` (`389` R, `7,625` C) | PASS |
| **Bench B — Full-Chip Signoff** | Tier 1 Contract → `RustLayout` → `rusteda abstract promote --run-checks` (Tier 3) → `rusteda sync --target road` | **0** `design.json` edits, **0** P&amp;R re-runs (`7/7` cached), **29/29** steps green · full-chip `RustDRC` **0/103** main, **0/28** ant, **0/2** latchup · full-chip `RustLVS` **PASS** (`1,681` devices, `812/812` nets) | PASS |
| **Bench B — 3-PDK Transistor Parity** | Foundry compact models (`IHP PSP103`, `SKY130A BSIM4`, `GF180MCU D BSIM4`) | **`256 / 256`** rail-to-rail exact codes (`0` missing, `max_code_error = 0`) on all 3 PDKs (`1.2 V / 1.8 V / 3.3 V`) | PASS |
| **Bench B — 3-PDK Virtual P&amp;R** | 8-bit `sar_adc_top` (`0` drawn analog polygons) | IHP (`2.12 s`, HPWL `−31.0%`), SKY130A (`2.11 s`, `−28.6%`), GF180 (`2.40 s`, `−36.2%`) | PASS |
| **Bench C — Digitally-Assisted LDO** | RTL + Routed IHP Gates (`routed.v` + genuine Liberty SDF 3.0, formal LEC `equivalent`) | RTL regulates **`0.9033 V`** (`trim = 42`); routed gates with real Liberty NLDM + sink-cap Elmore SDF delays settle in the ±1 LSB bang-bang limit cycle at **`0.9008 V`** (`trim = 41`, equilibrium `42.13`) | PASS |
| **AMS Bridge Overhead (`active_overhead_gate`)** | Dedicated bridge benchmark harness (separate from Bench C LDO) | Idle **`3.82%`** (`≤ 5%`, zero-bridge baseline), active **`11.11%`** (`≤ 20%`, 1,000 crossings + 2,000 D2A) | PASS |
| **Bench D — Bidirectional Pad** | Open-drain `1 → 0 → 1` + seeded contention | Clean `1 → 0 → 1` (`0` false diagnostics) + seeded `AMS_BIDIR_CONTENTION` caught | PASS |

¹ *Measurement scope note:* The 256-sample SAR ADC sweep places one sample at the exact center of each code bin (`single_midpoint_per_code`), verifying monotonic `256/256` exact code recovery (`max_code_error = 0`, `0` missing codes) across all four views and three PDKs; full DNL/INL transition-edge linearity requires a dense multi-hits-per-code ramp sweep. Similarly, the standalone `cosim_extracted.json` fixture references pre-layout netlists while `run_phase9_e2e.py` performs live `RustLayout` → `RustRCX` PEX extraction and genuine Liberty NLDM SDF back-annotation.

Reproduce all 20 gates on LLVM `--release` binaries:

```sh
python3 benchmarks/mixed_signal/run_phase9_e2e.py \
  --work-dir .work/mixed_signal_verify \
  --out .work/mixed_signal_receipt.json \
  --sar-samples 256 --workers 8
```

See [Mixed-Signal Benchmarks](../benchmarks/mixed_signal/README.md), [Phase 9 End-to-End Runner](../benchmarks/mixed_signal/run_phase9_e2e.py), and the machine-readable [Phase 9 Receipt](benchmarks/mixed-signal-receipt.json).
