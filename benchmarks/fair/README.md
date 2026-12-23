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
