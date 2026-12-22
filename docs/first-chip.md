# Your first chip

Start with a synchronous counter. One output changes slowly enough to follow
from the RTL through a mapped register and into a routed wire.
The [example](../examples/first-chip/README.md) includes RTL, constraints,
two process configurations and a script that checks the results.

## Preview without a process kit

Run from the root of a recursive checkout with the pinned Rust toolchain.
The second command checks the shipped configuration against the compiled
CLI. It uses Python for the harness and needs no installed process data.

```sh
sh examples/first-chip/build.sh cli
python3 scripts/audit_release.py first-chip --fixtures
```

## Build a layout

Follow the [process installation instructions](../examples/first-chip/README.md#prepare-a-physical-run).
Use the IHP configuration below or substitute `sky130.design.json` and a
different output directory for SKY130A. Both enable resizing, lint and
equivalence checking.

```sh
sh examples/first-chip/build.sh companions
bin=.work/target/RustEDA/release/rusteda
cfg=examples/first-chip/ihp.design.json
"$bin" flow run --config "$cfg" --output .work/counter --verify native --format text
```

<!-- facts:first -->
The recorded runs took 1.92 s on IHP and 2.31 s on SKY130A. Both used fresh output directories after installation. These times exclude setup and independent verification.
<!-- /facts:first -->

Open `.work/counter/artifacts/export_gds/design.gds` and inspect the routed
clock. Compare `.work/counter/manufacturability.md` with the verdicts in
`.work/counter/flow-receipt.json`. A missing stage or incomplete coverage
disqualifies the candidate.

<!-- facts:counter_limits -->
The counter passed 17 native checks. IHP still reported 24 disabled endpoints and the same number of pins without pulse-width checks. Changing the increment to three exposed 4 transition violations at the SKY130A slow corner.
<!-- /facts:counter_limits -->

## Make a check fail

Run the following command after the successful run.

```sh
"$bin" flow run --config "$cfg" --output .work/counter --skip lec --format text
```

Expect `[PARTIAL]` and exit code 1. Find `lec` in `skipped_checks`. Even if
a cached proof exists, the current request omitted that check. Repeat the
full command without `--skip lec` to repair the run.

Use `python3 scripts/audit_release.py first-chip --live --pdk ihp,sky130`
to verify both installations and exercise the full
[recorded sequence](../benchmarks/first-chip.json). It runs in a fresh
directory and checks invalidation after RTL, constraint and binary changes.
GF180MCU D is a preview and has no passing fixture in this example.
