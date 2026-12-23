# Reading RustEDA benchmarks

Start with the exact question a run answers. Comparing two implementations
of the same RTL measures different work from comparing two checkers on the
same layout.

| Record | What it can tell you | Limit |
| --- | --- | --- |
| [Counter batch](receipts.md) | Native throughput and sampled physical checks | No promoted candidates |
| [Controller pilot](agents/pilot.md) | Strict completion on a fixed recovery task | Small sample and a constrained interface |
| [IHP replay](verification.md#ihp-sg13g2) | Marker stability across revisions | A single layout with violations |
| [Electromagnetic replay](how-we-test.md#electromagnetic-solver-replay) | Accuracy checks, repeatability and missed budgets | Stored reference data and a shared machine |
| [December implementation runs](benchmarks/multi-design.md) | Wall time and physical trade-offs for four designs | Different recipes and incomplete electrical checks |
| [Integration history](benchmarks/phase10-pure-rust-campaign.md) | Which historical stages produced artifacts | Different configurations and incomplete physical coverage |
| [Mixed-signal campaign](mixed-signal.md) | Bridge cost and event count on the recorded stimulus | Simulated examples |
| [Corrections](errata.md) | Which conclusions were withdrawn and why | Original evidence retained in Git |

## December implementation trade-offs

<!-- facts:summary -->
On an Apple M6 at a 50 ns constraint, 3 of 4 designs passed the historical flow policy. PicoRV32 failed strict equivalence (`LEC004`). Electrical coverage was partial. Our OpenROAD-based recipe omitted post-route antenna repair, clock-net repair and slew and capacitance margins.

| Metric | RustEDA | Our OpenROAD-based recipe |
| --- | --- | --- |
| RTL through layout checks | 8.69 to 18.75 s | 242 to 527 s |
| Peak memory | 1.3 to 2.9 GiB | 1.7 to 3.5 GiB |
| Cell area | +3.7% to +13.9% | Lower on 4 of 4 |
| Wire length | −7.0% to +46.7% | Lower on 3 of 4 |
| Vias | +9.2% to +79.2% | Lower on 4 of 4 |

Ranges include the failed run. [Full results and limits](https://lab-emi.github.io/RustEDA/benchmarks/multi-design/).
<!-- /facts:summary -->

## Before using a result

Check the commit and working-tree state, tool binaries, process revisions,
clocks, input hashes, host, threads and acceleration mode. Verify the
outputs and inspect rejected candidates and missing data before comparing
resource costs. A measured zero, an unknown and a waived limit have different
meanings.

![Review the inputs, work, checks, costs, timing and independent reference](assets/rusteda-amdahl-breakdown.svg)

See the [matched-input clock sweep](comparisons.md#matched-input-clock-sweep) and
[how to read check coverage](verification.md).
