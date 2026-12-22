# Electromagnetic solver replay

The [record](results.json) identifies the suite commit, module, executable,
scripts, stored reference tree and gate inputs. On a clean recursive
checkout of that suite revision, build the CLI using the pinned toolchain.
On macOS with Metal, set `RUSTEMS_REFERENCE` and `RUSTEMS_GATES` to absolute
paths to the original Palace and gate data, respectively. Compare both tree
digests before interpreting a new run. The data are separate inputs.

```sh
export CARGO_TARGET_DIR="$PWD/.work/target/RustEMS"
(cd modules/RustEMS && cargo build --release --locked --bin rustems)
python3 benchmarks/ems/measure.py
```

Keep the directory printed by the runner. From the documentation checkout
with the locked docs environment, run `python3 benchmarks/ems/project.py "$RUN"`
with `RUN` set to that directory. The projector checks the raw digest,
source state and live sections. It normalizes CPU labels and drops ratios
against older Palace times. Both the original and intermediate digests
remain available. No cached calibration or RF run is counted as live.

An outer exit of zero means the selected sections returned results. Inspect
each `under_budget` and `invariants_passed` field independently. CPU and
GPU observations belong to the indicated kernel and workload. The machine
was shared. Reference times are historical and cannot establish a speedup.
