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
