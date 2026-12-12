# RustEDA Mixed-Signal Benchmark Suite

Clean-room mixed-signal verification benchmarks qualifying `rusteda-ams`, `RustSchem`, `RustSys`, `RustSim`, `RustSpice`, `RustROAD`, `RustLayout`, `RustDRC`, `RustLVS`, and `RustRCX` across all three PDKs (`ihp-sg13g2`, `sky130A`, `gf180mcuD`).

## Benchmark A — RC + Schmitt Trigger FSM (`bench_a_rc_schmitt/`)
- **RTL**: `rc_schmitt_fsm.sv` (async reset, Schmitt-edge cycle counter, inverted digital feedback).
- **Analog**: `rc_schmitt_analog.sp` (linear `R=10k, C=1p` driven by rail-referenced D2A bridge resistors `R__d2a_hi_fb` / `R__d2a_lo_fb`).
- **Analytic Oracle**: `analytic_oracle.py` computes closed-form crossing timestamps to full IEEE-754 double precision (`<= 10 fs` smooth-oracle gate, `<= 1 ps` production gate).

## Benchmark B — IHP SG13G2 8-bit SAR ADC (`bench_b_sar_adc/`)
- **Digital RTL**: `rtl/sar_ctrl.sv` + `rtl/sar_adc_top.sv` + `rtl/tb_sar_ctrl.sv` (synthesizes cleanly on `ihp-sg13g2`, `sky130A`, and `gf180mcuD`, passing 256/256 codes in both RTL and gate-level `rustsim`).
- **Functional Verilog-A View**: `va/sar_cmp.va` + `va/sar_cdac.va` (compile cleanly via `openvaf-r` to `.osdi`).
- **Transistor 3-PDK Views**: `spice/sar_cmp_ihp.sp` (IHP SG13G2 1.2 V PSP103), `spice/sar_cmp_sky130.sp` (SKY130A 1.8 V BSIM4), and `spice/sar_cmp_gf180.sp` (GF180MCU D 3.3 V BSIM4) rail-to-rail complementary folded comparators + `spice/sar_cdac_ihp.sp` (8-bit R-2R + capacitive load DAC exact to `< 1e-15 V`), all passing 256/256 codes (`DNL = 0`, `INL = 0`).
- **Abstract Spec & Post-Layout Signoff**: `sar_analog_spec.json` + `modules/RustLayout/fixtures/bench_b/` (`sar_analog.ops.json`, `sar_analog.abstract.json`, `sar_analog_macro.cdl`) driving Tier 0–1 virtual abstracts, custom 47-device IHP layout, Tier 3 DRC/LVS/PEX promotion, full-chip merged GDS signoff, and 256-code post-layout extracted PEX + routed-SDF co-simulation.

## Benchmark C — Digitally-Assisted LDO (`bench_c_ldo/`)
- **Digital RTL**: `rtl/ldo_ctrl.sv` + `rtl/tb_ldo_ctrl.sv` (6-bit saturating up/down trim controller; verified RTL + synthesized 42-cell IHP SG13G2 gates).
- **Analog Plant**: `spice/ldo_analog.sp` (6-bit binary-weighted pass-device array regulating `Vref = 0.9 V` from `Vdd = 1.2 V` across a `1 mA -> 20 mA` load step with rail-bounded error comparator).

## Benchmark D — Bidirectional Tri-State / Open-Drain Pad (`bench_d_bidir/`)
- **Digital RTL**: `bidir_pad.sv` (`inout wire pad` tri-state open-drain transceiver with output enable `oe`, `dout`, `din`).
- **Analog Plant**: `bidir_analog.sp` (10 kΩ pull-up + 100 fF pad capacitance + `R__bidir_hi_pad`/`R__bidir_lo_pad` bidirectional connect module).
- Verifies clean `1 -> 0 -> 1` release without self-latching AND catches seeded electrical contention (`AMS_BIDIR_CONTENTION`).

## Canonical Co-Simulation Schemas
- **Run Config (`rusteda.ams-run.v1`)**: Declarative mixed-signal setup (`analog`, `digital`, `power_domains`, `bridges`, `stop_time_fs`, `crossing_tol_fs`, `max_delta_cycles`).
- **Mixed Waveform Output (`rusteda.mixed-dataset.v1`)**: Synchronized `analog` vectors (`time_s`, `signals`), exact 1 fs 4-state `digital` transition streams (`width`, `left`, `right`, `[time_fs, value_4state]`), `bridges` crossing event log, and solver `stats` (`accepted_steps`, `rejected_steps`, `crossing_refinements`, `digital_events`, `delta_cycles_max`, `nr_iterations`, `lu_factorizations`).

## Qualification Utilities
- `eval_adc_metrics.py`: Computes missing codes, DNL, INL, offset, and pass/fail gates from 8-bit SAR ADC sweeps.
- `spef_to_sdf.py`: Converts `RustROAD` IEEE 1481 `SPEF` + `routed.v` into IEEE 1497 `SDF 3.0` (`INTERCONNECT` Elmore RC + cell `IOPATH`) for post-layout routed-gate SDF + SPICE co-simulation.
- `run_mixed_signal_campaign.py`: Runs quiet-host LLVM `--release` Benchmarks A–D, 10× multi-thread (`1/4/8`) determinism checks, and emits portable `rusteda.v1` receipts with engine commit SHAs and zero local machine paths.
- `run_phase9_e2e.py`: Executes all 20 official Phase 9 end-to-end G1–G8 qualification gates (v2 `.rschem` RTL/VA import & partition, 3-PDK virtual SAR P&R, `RustSchem` stacked Mixed Plot SVG/PDF/PNG & measurements, `RustLayout` 126-test 3-PDK PCell/ECO/Bench B suite, Tier 1→3 real layout promotion + 0-edit/0-reroute full-chip signoff GDS/DRC/LVS, 4-view 256-code SAR comparison including real `RustRCX` extracted PEX + routed-SDF, 3-PDK foundry transistor sweeps, Bench A/C/D, 3-tool `rusteda.focus.v1`, and repo hygiene), emitting `docs/benchmarks/mixed-signal-receipt.json`.
