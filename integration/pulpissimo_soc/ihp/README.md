# PULPissimo IHP SG13G2 / EZ130 SRAM test

Start with the [adapter simulation](#adapter-simulation) to test the
local memory interface. It runs independently of the SoC input conversion.
The earlier [full-SoC measurements were withdrawn](../README.md) because
the conversion changed AXI request packing. The synthesis procedure below
is retained for diagnosis.

## Files

- `tc_sram_ihp.v` — PULPissimo `tc_sram` adapter plus the blackbox declaration
  of the official 1024×32 single-port macro. The adapter maps 8 or 16 macros to
  the PULPissimo 8192- or 16384-word banks, including byte-mask expansion and
  one-cycle read selection.
- `prepare_ihp.py` — replaces the behavioral `tc_sram` in the prepared
  PULPissimo input, marks the macro Liberty cell `is_macro_cell`, and writes an
  input manifest with every hash. The PDK is never edited in place.
- `simulate_ihp_sram.py` and `sim/tb.v` — Verilator smoke test of the adapter
  against the official `-DFUNCTIONAL` macro model.

## Inputs

- Freshly prepared PULPissimo Verilog from [the converter](../prepare.py).
- EZ130 8T TT Liberty,
  `ez130_8t_tt_1p20v_25c.lib`.
- Official IHP macro Liberty,
  `RM_IHPSG13_1P_1024x32_c2_bm_bist_typ_1p20V_25C.lib`.

The macro Liberty lacks the optional `is_macro_cell` attribute. The preparation
copy adds it so RustSys preserves the macro instead of trying to synthesize the
Liberty memory model. RustSys records the macro as an opaque instance; its
outputs are free cut points.

## Prepare and synthesize the diagnostic input

```sh
python3 integration/pulpissimo_soc/ihp/prepare_ihp.py \
  --input .work/pulpissimo-soc/pulpissimo_soc.v \
  --wrapper integration/pulpissimo_soc/ihp/tc_sram_ihp.v \
  --macro-lib "$IHP_SRAM_LIB/RM_IHPSG13_1P_1024x32_c2_bm_bist_typ_1p20V_25C.lib" \
  --output .work/pulpissimo-soc-ihp/pulpissimo_soc_ihp.v \
  --out-lib .work/pulpissimo-soc-ihp/RM_IHPSG13_1P_1024x32_c2_bm_bist_macro.lib \
  --manifest .work/pulpissimo-soc-ihp/input.json

python3 integration/pulpissimo_soc/run_synthesis.py \
  --input .work/pulpissimo-soc-ihp/pulpissimo_soc_ihp.v \
  --lib "$EZ130_LIB/ez130_8t_tt_1p20v_25c.lib" \
  --extra-lib .work/pulpissimo-soc-ihp/RM_IHPSG13_1P_1024x32_c2_bm_bist_macro.lib \
  --rustsys /path/to/rustsys --top pulpissimo_soc_wrapper \
  --threads 16 --memory-gib 32 --timeout 900 \
  --output .work/pulpissimo-soc-ihp/pulpissimo_soc.v \
  --report .work/pulpissimo-soc-ihp/report.json \
  --receipt .work/pulpissimo-soc-ihp/receipt.json \
  --label "PULPissimo SoC, IHP SG13G2 TT, EZ130 + 80 official SRAM macros"
```

## Adapter simulation

Run from the RustEDA root with Verilator on `PATH`. Point
`IHP_SRAM_VERILOG` at the externally installed `libs.ref/sg13g2_sram/verilog`
directory. It must contain `RM_IHPSG13_1P_1024x32_c2_bm_bist.v` and
`RM_IHPSG13_1P_core_behavioral_bm_bist.v`. No PULPissimo checkout,
Liberty library or synthesis result is needed.

```sh
python3 integration/pulpissimo_soc/ihp/simulate_ihp_sram.py \
  --wrapper integration/pulpissimo_soc/ihp/tc_sram_ihp.v \
  --ihp-verilog "$IHP_SRAM_VERILOG" \
  --workdir .work/pulpissimo-soc-ihp/sim
```

The [testbench](sim/tb.v) writes distinct values at row 5 of each
of 16 macros, then reads them in reverse order. It also checks a
disabled write at the last address and all 16 byte masks at address 7.
The adapter ties `A_DLY` high. A model that checks this input can stop
at time zero if it is low.

A successful built-in run prints `PASS tc_sram banks=16 masks=16 disabled_write=1`.
Inspect `result.json` in the work directory for the adapter, testbench
and model digests. With `--tb`, a custom testbench must print a line
starting with the word `PASS` and exit successfully. Custom tests have
no recorded built-in coverage. Local receipts include machine paths.
Keep them private.

The [project notice](../../../THIRD_PARTY_NOTICES.md) explains the scope
of the replacement testbench. Its results address this adapter only.
They provide no evidence of full-SoC equivalence, timing or physical checks.
