# Inspect a result

A receipt describes one execution. Compare the source revision, effective
inputs, process files, executable hashes and checks before using its numbers.
The [catalog](../facts/catalog.json) records the source, timing boundary
and scope for each measurement. The [claims registry](../facts/claims.json)
records formulas, units and rounding.

## Counter throughput

<!-- facts:grid -->
2026-12-22 · Apple M6 · IHP SG13G2.
24 of 24 designs passed native checks in 16.70 s of wall time. The table shows increment by column and width by row.

| Bits | +1 | +3 | +7 | +15 |
| ---: | --- | --- | --- | --- |
| 8 | Pass † | Pass † | Pass | Pass |
| 12 | Pass | Pass | Pass | Pass |
| 16 | Pass | Pass † | Pass | Pass † |
| 20 | Pass | Pass † | Pass | Pass |
| 24 | Pass | Pass | Pass † | Pass |
| 32 | Pass | Pass | Pass | Pass |

† KLayout found no geometry or antenna markers in the 6 layouts selected before the run. Independent timing and connectivity checks are missing. Every candidate remains unverified and unscored.
<!-- /facts:grid -->

Four workers ran at most two flow threads each. The timer includes job
dispatch, native runs and local validation. Preflight, compilation and the
later KLayout runs are separate. A single batch cannot measure run-to-run
variance. Each row has its own cost and output identity.

[Protocol](../benchmarks/loop/protocol.json) · [Runner](../benchmarks/loop/run.py) ·
[All attempts and reference hashes](../benchmarks/loop/results.json)

## Follow one row

1. Select the width and increment. Reconstruct the RTL from the pinned
   [counter](../examples/first-chip/counter.sv) and compare the input digests.
2. Check `cost.exit_code`, `cost.timed_out`, `coverage` and `native`.
   The raw receipt hash identifies the private original.
3. For a sampled row, match `gds_sha256` with the external report and check both
   rule decks. `score` stays null. [Why the candidate is unverified](agents/scoring.md).
4. Use the [first-chip projection](../benchmarks/first-chip.json) to contrast
   a clean run with a warm run, an invalidated cache and a skipped proof.

## Reproduce the checks

Run `python3 scripts/audit_release.py receipts --check` from the suite root
in the [documentation environment](development.md). This verifies stored data.
For a fresh batch on macOS, install the first-chip tools and IHP process
inputs, put KLayout on `PATH` and run `python3 benchmarks/loop/run.py`
in a clean recursive checkout. The command creates a new local directory.

[Historical results](archive.md) have a separate status. Regenerating a
page from its JSON cannot establish that the experiment would pass today.
