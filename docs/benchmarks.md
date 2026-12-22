# Reading RustEDA benchmarks

Start with the exact question a run answers. Comparing two implementations
of the same RTL measures different work from comparing two checkers on the
same layout.

| Record | What it can tell you | Limit |
| --- | --- | --- |
| [December implementation runs](benchmarks/multi-design.md) | Wall time and physical trade-offs for four designs | Different recipes and incomplete electrical checks |
| [Integration history](benchmarks/phase10-pure-rust-campaign.md) | Which historical stages produced artifacts | Different configurations and incomplete physical coverage |
| [Mixed-signal campaign](mixed-signal.md) | Bridge cost and event count on the recorded stimulus | Simulated examples |
| [Corrections](errata.md) | Which conclusions were withdrawn and why | Original evidence retained in Git |

## Before using a result

Check the commit and working-tree state, tool binaries, process revisions,
clocks, input hashes, host, threads and acceleration mode. Verify the
outputs and inspect rejected candidates and missing data before comparing
resource costs. A measured zero, an unknown and a waived limit have different
meanings.

![Review the inputs, work, checks, costs, timing and independent reference](assets/rusteda-amdahl-breakdown.svg)

See [how the reference tools are used](comparisons.md) and
[how to read check coverage](verification.md).
