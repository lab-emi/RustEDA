# Matched-input clock sweep

Run `python3 benchmarks/fair/run.py` from a clean recursive checkout on macOS with BSD time and the release companions under `.work/target`. Use the same binaries for every point. Start with the pinned tools in [the first-chip guide](../../docs/first-chip.md). The host also needs OpenROAD, OpenSTA, Verilator, Yosys/ABC, KLayout, Magic and Netgen on `PATH`.

Set `RUSTEDA_WORK` to a private directory with the RTL tree in [protocol.json](protocol.json). The files are identified by their relative names and SHA-256 digests. See [the input history](../history/rtl-inputs.json). Set `IHP_ROOT` and `SKY_ROOT` to the installed PDK directories with the first-chip hashes. Set `LL_DRIVER` and `LL_PYTHON` to the LibreLane CLI and its virtual environment interpreter, and `PYOSYS_DIR` to a directory with a compatible pyosys wheel. Use simple absolute paths without spaces or Tcl syntax.

The LibreLane arm runs the Classic flow. The [adapter](yosys) dispatches Python scripts to pyosys for installations where Yosys lacks a Python interpreter. A private IHP configuration view maps CELL_LIBS to LIB and selects the same three voltage corners used for the other arms. It leaves installed files unchanged. The separate [OpenROAD recipe](../../scripts/bench_m6_same_host.py) applies slew and capacitance margins, repairs clock nets, checks antennas after detailed routing, attempts repair and routes again.

Each arm gets a fresh directory, a shared period-specific SDC, a CPU budget and one attempt. Compare the outer wall time only as an observation of each entire job. Tool coverage, defaults, internal parallelism, extraction, power grids and area accounting can differ. The native arm includes external checks on its outputs. “Reported” means the harness produced a summary. Read the exit status, individual checks, timing coverage and SDC identity before drawing conclusions. A negative marker count means a missing check. No frequency extrapolation, ranking or speed ratio is computed.

The runner writes private logs, a checkpoint after every arm and a final projection under `.work`. A projection includes stdout and stderr digests even when a tool dies before writing a receipt. Review the projection for paths and file identities before publishing it. Keep failed attempts alongside any new run.

## Recover after a host restart

First confirm that the original supervisor and all its workers have
exited. Preserve the entire run directory. Use the same environment,
tools and original clean checkout. Set `RECOVERY_SCRIPT` to the absolute
path of [resume.py](resume.py) from a checkout that includes it, and
`RUN_DIRECTORY` to the directory printed by the original runner.

```sh
python3 "$RECOVERY_SCRIPT" "$RUN_DIRECTORY" --reason host-restart
```

The script checks tool and input hashes, validates the completed prefix
against the schedule and saves a copy of the pre-restart checkpoint.
It preserves an interrupted job as an attempt with unknown cost and
exit status. An uncollected summary or a later job directory stops
recovery for review. Only untouched jobs run, in their original order.

## Inspect the frozen run

[Results](results.json) record the checkout, selected tools, installed
process inputs and run order. Use the `commit` in this file for the run,
then apply [the projection](project.py) from the revision containing the
results. Retain the original directory printed by the runner.

The original series spanned a host restart. The first 27 recorded
attempts were checked byte for byte against the saved checkpoint.
The next OpenROAD job had reached the routing script. No duration,
resource usage, exit code or final layout was available. Its retained
file hashes and the recovery script digest are in the results. The
remaining eight jobs ran in order. There were no replacement attempts.

```sh
python3 benchmarks/fair/project.py "$RUN_DIRECTORY" > .work/clock-sweep.json
python3 scripts/audit_release.py receipts --check
```

The first command verifies the private checkpoint, inputs, logs and layout
hashes, then emits a new public projection. The second audits the tracked
result. It reconstructs the runner's original projection digest and checks
the order, budgets, repairs, corner reports and missing data. Compare a new
run by design, period and tool. Each run has its own times and paths.

All three arms used the same RTL and period-specific input SDC. The runner
checks the copied SDC where available. It cannot confirm which constraints
a failed driver applied. The harness asked for five detailed-route repair
iterations. Check the repair warning, the actual net counts and independent
antenna checks before interpreting an OpenROAD result. See the [complete
tables](../../docs/comparisons.md) for limitations.
