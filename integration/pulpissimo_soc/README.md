# PULPissimo SoC synthesis benchmark inputs

**The historical full-SoC synthesis results are withdrawn.**
An earlier input conversion removed `sv2v_cast_*` width conversions.
Inside a concatenation this changed how AXI request fields lined up.
The [withdrawal record](https://github.com/lab-emi/RustEDA/commit/727453904d76358ef35abc02e87ab0fb8dd99df6)
covers both SKY130 and IHP. The standalone `ibex_core` run used
the same prepared input. Its equivalence to the original RTL remains
unverified.

The preparation script now preserves those conversions. Use the commands
below to investigate the converted input. A new performance comparison
requires validation against the original RTL, including AXI field packing.
The independent [SRAM adapter test](ihp/README.md) checks a smaller interface.

## Scope

- Upstream design: [pulp-platform/pulpissimo](https://github.com/pulp-platform/pulpissimo)
  at `bfc3d9a1ef72443464509a22d948f0a6f5b65b4c` (2024-05-30).
- Configuration: `CORE_TYPE=1` (Ibex RV32IMC), `USE_XPULP=0`, `USE_FPU=0`,
  `USE_ZFINX=0`, `USE_HWPE=0`, `SIM_STDOUT=0`.
- Completed benchmark top: `ibex_core`, the core instantiated by the SoC.
- Full SoC attempt top: `pulpissimo_soc_wrapper`, a benchmark wrapper around the
  upstream `soc_domain`. Pads, pad multiplexing, clock generation and the FLL
  are excluded; those are board-level IO and clocking, not standard-cell logic.
  Full-SoC equivalence remains unverified.
- Technology: SKY130A `sky130_fd_sc_hd`, TT 25 °C / 1.80 V.
- Producers: RustSys and a bounded Yosys 0.70/ABC reference, both invoked as
  ordinary external commands.

The wrapper excludes the upstream padframe and bidirectional pads to
isolate SoC standard-cell logic.

## Prepare

`prepare.py` performs the deterministic conversion. It needs a working
[Bender](https://github.com/pulp-platform/bender) and
[sv2v](https://github.com/zachjs/sv2v) executable. Bender fetches the pinned
dependency revisions from `Bender.lock`. Use a disposable checkout. The
script repairs one manifest in the local Bender dependency directory.

```sh
python3 integration/pulpissimo_soc/prepare.py \
  --source /path/to/pulpissimo \
  --workdir .work/pulpissimo-soc \
  --bender /path/to/bender \
  --sv2v /path/to/sv2v
```

The script records the source commit, `Bender.lock`, Bender target set, every
conversion counter, and the SHA-256 of the prepared Verilog in
`.work/pulpissimo-soc/input.json`.

### What preparation changes

Inspect the preparation counters and output digest before comparing runs.

- `pragma translate_off` blocks are removed; they are explicitly
  non-synthesizable assertions, prints and coverage code.
- The `adv_dbg_if` `Bender.yml` trailing comma is repaired in the Bender
  checkout so Bender 0.32.1 can list its sources.
- Three undeclared ports/parameters in the unused SCM
  `register_file_1w_64b_1r_32b` module are disconnected; sv2v resolves every
  module binding even when the module is unreachable.
- The converter preserves `sv2v_cast_*` functions and calls, including
  those that select a narrower operand inside a concatenation.
- `initial` blocks that only call `$finish`/`$fatal` are removed.
- Two generated default-index width expressions are rewritten to the local
  `IdxWidth` constant (an sv2v code-generation repair).
- The dropped `APB.Master` object in the sv2v wrapper is repaired: the inlined
  `pulp_soc` APB ports connect directly to the wrapper's plain APB ports.
- Modules in the unreachable FPU path (`fpnew_*`, `cv32e40p_fp_wrapper`) are
  removed. The selected configuration has no FPU; the Ibex path does not
  reference them.

## Run

```sh
python3 integration/pulpissimo_soc/run_synthesis.py \
  --input .work/pulpissimo-soc/pulpissimo_soc.v \
  --lib "$(./rusteda library sky130_fd_sc_hd --corner tt)" \
  --rustsys /path/to/rustsys --top ibex_core \
  --param MHPMCounterNum=10 --param RegFile=2 --param DbgTriggerEn=1 \
  --output .work/pulpissimo-soc/ibex_core.v \
  --report .work/pulpissimo-soc/ibex_core.json \
  --receipt .work/pulpissimo-soc/receipt.json \
  --threads 16 --memory-gib 32 --timeout 7200
```

The runner measures the whole RustSys process with GNU time: read, elaborate,
AIG construction, mapping and export. A timeout leaves the receipt
`status: timeout` and `metrics: null`; it is never reported as zero.

## Reference run

```sh
python3 integration/pulpissimo_soc/run_reference.py \
  --input .work/pulpissimo-soc/pulpissimo_soc.v \
  --lib "$(./rusteda library sky130_fd_sc_hd --corner tt)" \
  --yosys /path/to/yosys --top ibex_core \
  --param MHPMCounterNum=10 --param RegFile=2 --param DbgTriggerEn=1 \
  --output .work/pulpissimo-soc/ibex_core-yosys.v \
  --stat .work/pulpissimo-soc/ibex_core-yosys-stat.json \
  --receipt .work/pulpissimo-soc/ibex_core-yosys-receipt.json
```

The reference runner selects modules reachable from `--top` and uses
a bounded ABC profile. Its receipt records the limits.

## Evidence needed for a new comparison

Start with a fresh conversion. Keep its input manifest and both tool
receipts together. Verify the converted interface against the upstream
design before interpreting measurements. The old timeout and memory
observations describe the withdrawn input only. See the
[correction log](../../docs/errata.md) for the scope of the withdrawal.
