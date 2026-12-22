# How we test

A fast run is useful when it answers the right question. Start with a
known input, introduce a small fault and check that the verdict changes.
Only compare cost after you have checked what each run actually did.

## Follow one design

1. Run [the first chip](first-chip.md). Compare a fresh output directory with
   a warm one. Change the RTL and the constraints independently. Verify
   invalidation when an executable changes.
2. [Omit a proof](agents/controls.md) and check the exit, run verdict and
   the per-stage evidence. Success in a previous invocation cannot satisfy
   the current request.
3. Pick one candidate from the [counter batch](receipts.md). Trace the
   input, output and reference-tool digests. The sampled physical checks
   leave independent timing and connectivity open.
4. For a controller test, [freeze the task](agents/pilot.md) before the
   first trial. Count missing answers and invalid decisions in the denominator.

## Layout coverage

The [process cards](verification.md) separate local rule counts, identifier
overlap and results on actual shapes. In a planted-fault experiment we know
what changed. For a real layout we compare markers at matched units and
layers and investigate disagreement. Two identical marker lists can still
miss the same defect.

## Electromagnetic solver replay

<!-- facts:ems_replay -->
On 2026-12-22 the Apple M6 completed 7 live sections of campaign 0.2.0 with `rustems 0.1.0` at revision `2219557047f6`. **3 of 4 adaptive sweeps missed their budgets.**

| Sweep | Wall (s) | Budget (s) | Result |
| --- | ---: | ---: | --- |
| `ihp_ind_1turn_oct_201pt` | 1.659 | 1.5 | Over budget |
| `ihp_tline_ms_50ohm_201pt` | 2.553 | 1.5 | Over budget |
| `lna_launch_ro4350b_201pt` | 4.532 | 5.0 | Within budget |
| `microstrip_50ohm_ro4350b_201pt` | 12.368 | 5.0 | Over budget |
<!-- /facts:ems_replay -->

This run used a clean checkout and shared the machine with other jobs.
The budget is per sweep. Completing the campaign does not require meeting
every timing target. The result gives no estimate of idle-host performance.

The live solver checks include passive structures, distributed conductors,
amplifier subcircuits, a comparison of dense and fast solvers, adaptive
sampling, GPU batch solves and CPU repeatability. Palace field results
were already on disk. Earlier calibration and [RF optimization](agents/rf.md)
outputs are listed as cached and excluded from the live rows.

[Solver record](../benchmarks/ems/results.json) ·
[Replay procedure](../benchmarks/ems/README.md) ·
[Earlier measurement correction](errata.md)

## Read the comparison boundary

For end-to-end flows, match RTL, effective constraints, process data and
the last included step. Report differences in placement, repair and
verification settings. Keep timeouts, memory and negative slack beside
the area and routing costs. See [comparison methods](comparisons.md)
and [historical records](archive.md).
