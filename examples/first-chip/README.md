# Run your first chip

The [counter](counter.sv) increments a 24-bit register on the rising clock
edge. A low `rst_n` clears it synchronously. Its sole output, `tick`, is
the most significant bit. The [constraints](counter.sdc) set a 10 ns clock,
input and output delays, and explicit limits for fanout, transition time and
capacitance. Both [IHP](ihp.design.json) and [SKY130A](sky130.design.json)
enable resizing, lint and logic equivalence checking (LEC).

## Inspect the CLI without a PDK

Use a recursive RustEDA checkout on Linux or macOS with Git, Python 3.11+
and the pinned Rust toolchain. Start at the suite root. Building and
installing process data are separate setup tasks and can take several minutes.
For a disposable checkout, see the [optional practice build](#optional-practice-build).

```sh
sh examples/first-chip/build.sh cli
python3 scripts/audit_release.py first-chip --fixtures
.work/target/RustEDA/release/rusteda flow schema
.work/target/RustEDA/release/rusteda flow steps
```

The fixture check calls the compiled CLI and verifies the example inputs.
It does not synthesize the circuit. The build helper uses Cargo. The Python
checker orchestrates separate native invocations and reads their receipts.

## Prepare a physical run

Build the companion executables from the submodule revisions in this checkout.

```sh
sh examples/first-chip/build.sh companions
```

Install only the process you intend to run. The native flow searches
`PDK_ROOT` and then `~/pdks`. Use a separate root for this example to avoid
selecting an older installation. The [expected inputs](expected.json) pin
the actual libraries, rules and layer maps. These pins apply to this
example, independently of the suite's library selector.

For IHP, prepare the [IHP Open PDK](https://github.com/IHP-GmbH/IHP-Open-PDK)
with the standard-cell views present. Use an empty destination for the clone.

```sh
export PDK_ROOT="$PWD/.work/first-chip-pdks"
mkdir -p "$PDK_ROOT"
git clone https://github.com/IHP-GmbH/IHP-Open-PDK.git "$PDK_ROOT/ihp"
git -C "$PDK_ROOT/ihp" checkout --detach cc9afba57e0ec1b5ba77e6bbb638ba9dbe5866b8
git -C "$PDK_ROOT/ihp" submodule update --init --recursive
```

For SKY130A, use the [Ciel](https://github.com/fossi-foundation/ciel)
package for the recorded open_pdks revision. Include `sky130_fd_sc_hd`.

```sh
export PDK_ROOT="$PWD/.work/first-chip-pdks"
ciel enable --pdk-root "$PDK_ROOT" --pdk sky130 e7a6777d157a9d94c7ac757457b9e4309e9e9000
```

If a package cannot be fetched, use an existing matching installation.
A missing executable, `PDK_UNAVAILABLE` or a file hash mismatch is a setup
problem. Resolve it before interpreting design checks. The complete exercise
below checks the selected file hashes before implementation.

## Read the first layout

Choose `ihp` or `sky130`. The following commands run IHP and retain the output.

```sh
bin=.work/target/RustEDA/release/rusteda
cfg=examples/first-chip/ihp.design.json
out=.work/counter-ihp
"$bin" flow run --config "$cfg" --output "$out" --verify native --format text
cat "$out/manufacturability.md"
```

Inspect `artifacts/export_gds/design.gds` inside the output with a layout
viewer. Locate the routed clock and the output pin. In `flow-receipt.json`,
check the top-level `ok` flag, the individual step statuses and the
`manufacturability.metrics` counts. The example expects 17 passing native
checks. Read the STA coverage as well. RustSTA classifies 24 IHP endpoints
as disabled and reports 24 pins without a pulse-width check. The result
does not qualify the design for fabrication. Simulation is optional and
disabled here. GF180MCU D is a preview and has no passing fixture here.

## Diagnose an incomplete run

After the first successful run, use the same output directory.

```sh
"$bin" flow run --config "$cfg" --output "$out" --skip lec --format text
```

Expect `[PARTIAL]`, `DESIGN_FLOW_FAILED` and exit code 1. The report lists
`lec` in `skipped_checks`, even when a prior proof is cached. Remove `--skip lec`
and repeat the full command to restore coverage. Never accept a cached evidence
field without checking the current stage status.

## Reproduce the checks

```sh
python3 scripts/audit_release.py first-chip --live --pdk ihp,sky130
```

Select one PDK with `--pdk ihp` or `--pdk sky130` if needed. The checker uses
a fresh directory under `.work`, verifies reuse, skips and restores LEC, then
changes and restores the increment. Adding three instead of one triggers
four slow-corner transition violations on the pinned SKY130A setup. The IHP
variant passes. The checker also changes an output delay and replaces a
compiled Rust launcher at the same path to test cache invalidation.
The local directory contains raw run logs, JSON receipts and a path-free
projection. Keep raw logs private. Check the revision and hashes before
sharing a projection.

## Optional practice build

To spend less time compiling on the first walkthrough, use a separate recursive
checkout with the same prerequisites. Run this block once from its root. It builds
the CLI and all seven companions. You can then skip the two regular build
commands above and follow the same PDK and layout instructions.

```sh
(
  set -e
  if test -e .work/target; then
    echo 'Use a fresh checkout for this exercise.' >&2
    exit 1
  fi
  export CARGO_PROFILE_RELEASE_OPT_LEVEL=0 CARGO_PROFILE_RELEASE_LTO=off
  export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
  sh examples/first-chip/build.sh cli
  python3 scripts/audit_release.py first-chip --fixtures
  sh examples/first-chip/build.sh companions
)
```

The parentheses limit the Cargo settings to the build. The resulting programs
remain **unoptimized** in the usual `release` directories. Expect longer runs.
Use the regular builds in your main checkout for benchmarks and release checks.
Keep download and setup times separate from the time to find the first layout.
