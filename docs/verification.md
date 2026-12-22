# What the checks cover

Use native checks to find problems as you edit. Confirm the final layout
with independent tools and the applicable process data. RustEDA makes no
claim of foundry approval or measured silicon performance.

## Native layout screening

<!-- facts:rules -->
| Process | Available native checks | Boundary |
| --- | --- | --- |
| IHP SG13G2 | 148 standard, 668 maximal | The standard flow does not run the maximal profile. The maximal audit matched 666 of 903 literal IDs. |
| SKY130A | 97 | Limited native rule set. Equivalent reference coverage is unmeasured. |
| GF180MCU D | 103 | Preview for the complete flow. Standalone component results remain useful. |
<!-- /facts:rules -->

Counts describe entries in [RustDRC decks](../modules/RustDRC/fixtures/pdk).
The IHP identifier audit and [counter](first-chip.md) use revision `cc9afba5`.
The separate library selector uses `5cccb161`. A shared identifier does not establish identical geometry,
connectivity, exceptions or thresholds. Planted faults test the selected
rules and input shapes. They cannot bound the number of missed defects
in an unrelated layout.

## Which rules can run?

<!-- facts:suites -->
| Native deck | Main | Antenna | Density | Latch-up |
| --- | ---: | ---: | ---: | ---: |
| IHP standard | 103 | 28 | 15 | 2 |
| IHP maximal | 607 | 29 | 30 | 2 |
| SKY130A | 76 | 13 | 6 | 2 |
| GF180MCU D | 73 | 20 | 8 | 2 |
<!-- /facts:suites -->

These are [deck entries](../modules/RustDRC/third-party/deck-rules.csv).
The selected suite, switches, input layers and process revision determine
what actually runs. A rule count is neither a coverage percentage nor a
count of independent manufacturing requirements.

### IHP SG13G2

The [layout exercise](check-layout.md) selects the main suite. The table
below uses all suites on `ocdcpro_poc`. The maximal deck adds `EXTB.c`
markers. Both profiles report violations. The nonzero exits are expected.

<!-- facts:profiles -->
| Profile | Threads | Rules | Markers | Exit | Wall (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| standard | 12 | 148 | 62 | 1 | 34.67 | 3.34 |
| standard | 1 | 148 | 62 | 1 | 148.66 | 2.03 |
| standard | 4 | 148 | 62 | 1 | 55.99 | 2.61 |
| maximal | 12 | 668 | 66 | 1 | 42.88 | 3.19 |
<!-- /facts:profiles -->

All marker hashes and per-rule counts matched the corresponding P2.1
records. The earlier checkout contained uncommitted changes. This clean
replay covers one design and a shared host. It cannot establish a timing
trend or agreement with an independent checker.

[Standard record](../benchmarks/drc/standard.json) ·
[Maximal record](../benchmarks/drc/maximal.json) ·
[Replay procedure](../benchmarks/drc/README.md) ·
[Historical inventory](../modules/RustDRC/benchmarks/p21-history.json)

Run the matching KLayout decks separately and compare markers and devices.
Review the I/O timing exclusions even if the native counter passes.

### SKY130A

The [counter](first-chip.md) exercises the digital flow. Its modified
increment exposes slow-corner transition failures. Use Magic for geometry,
Netgen for extracted connectivity and OpenSTA with the same timing views.
The [planted defects](agents/controls.md) cover specific shapes only.
Full rule equivalence and exhaustive timing coverage remain open.

### GF180MCU D

The end-to-end flow is a preview. Check the process variant and metal
stack before running layout tools. Keep component checks separate from
route completion. Use the applicable KLayout or Magic decks and verify
connectivity separately. The [historical fill cases](archive.md)
provide no signoff or full-flow acceptance result.

## How to evaluate a candidate

1. Freeze the design, constraints, corners, switch settings and required checks.
   Record the input and tool hashes before running the design.
2. Require the run to succeed. Verify each required stage, including equivalence
   before and after routing. A skipped check remains visible in the summary.
3. Inspect the timing coverage at every corner. Account for unconstrained
   endpoints, unavailable models, pins without limits and any declared
   top-level I/O exceptions. Treat partial coverage as incomplete.
4. Check DRC, antenna, LVS and power evidence against the same layout.
   Investigate differences with [reference tools](comparisons.md).
5. Only then compare timing, area, routing cost, memory and elapsed time.
   Keep the results for failed or timed-out candidates as well.

A successful read-only query can retrieve a failed run. Reused evidence must
match the same inputs and settings. The [historical corrections](errata.md)
show why a physical-check count alone can be misleading.
