---
title: RustEDA
description: Open-source chip design tools in Rust, built for engineers and automated design loops.
hide:
  - toc
---

<div class="eda-home" markdown="1">

<p class="eda-eyebrow">RustEDA · Open-source chip design tools</p>

<!-- facts:intro -->
# Chip design with the checks inside the loop.

**Fast, deterministic verification inside the design loop. Independent reference checks outside it.**
<!-- /facts:intro -->

An optimizer can improve a design only if its checks catch mistakes.
Run a counter from RTL to layout, then see what happens when you omit a proof.

[Run your first chip](first-chip.md){ .md-button .md-button--primary }
[Build an agent loop](agents/quickstart.md){ .md-button }

<!-- facts:terminal -->
```text
RustEDA Flow [PASS] design=counter pdk=ihp-sg13g2 device=auto elapsed=1.92s
```

2026-12-22 · Apple M6 · Fresh output directory, installed tools and IHP process data.
<!-- /facts:terminal -->

Research software. Native checks cover a subset of process rules. Confirm final candidates independently.

## The loop

**Change** one input → **Build** the affected stages → **Check** the evidence → **Score** eligible designs.

<!-- facts:durations -->
On the IHP counter, synthesis took 0.165 s, placement 0.329 s, routing 0.125 s, static timing analysis 0.361 s and layout versus schematic 0.099 s. These are selected stages of the fresh run.
<!-- /facts:durations -->

Keep the independent tools outside the optimizer's control.

<!-- facts:rsi -->
This is groundwork for **[chip RSI](https://lab-emi.github.io/RustEDA/agents/)** (recursive self-improvement)—the loop in which AI helps design the chips that run AI. Today, automated loops can execute checked flows and numerical optimizers have improved two RF designs in simulation. Tool self-improvement and silicon-closed loops remain open research.
<!-- /facts:rsi -->

## Which counters passed?

<div class="eda-grid" markdown="1">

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

</div>

[Inspect the attempts](receipts.md#counter-throughput) · [Read the scoring policy](agents/scoring.md)

## Can you fool the checker?

<div class="eda-controls" markdown="1">

**Partial** · Omit equivalence checking with `--skip lec`. The cached proof
cannot count for the current request.

**Reject** · Change the counter increment and test the transition limits.

<!-- facts:counter_limits -->
The counter passed 17 native checks. IHP still reported 24 disabled endpoints and the same number of pins without pulse-width checks. Changing the increment to three exposed 4 transition violations at the SKY130A slow corner.
<!-- /facts:counter_limits -->

</div>

For a geometric example, compare a narrow metal trace with its clean control.
The [planted-fault tests](../modules/RustDRC/tests/mutants_100.rs) also exercise
external process rules on selected examples. [Try the controls](agents/controls.md).

## Coverage by process

<!-- facts:rules -->
| Process | Available native checks | Boundary |
| --- | --- | --- |
| IHP SG13G2 | 148 standard, 668 maximal | The standard flow does not run the maximal profile. The maximal audit matched 666 of 903 literal IDs. |
| SKY130A | 97 | Limited native rule set. Equivalent reference coverage is unmeasured. |
| GF180MCU D | 103 | Preview for the complete flow. Standalone component results remain useful. |
<!-- /facts:rules -->

[Review the process limits](verification.md) · [Install process data](pdks.md)

## How it compares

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

[What changed in our numbers](errata.md) · [How to compare runs](comparisons.md)

## Built on open silicon

We thank the contributors to Yosys, ABC, OpenROAD, OpenSTA, KLayout, Magic,
Netgen, ngspice and LibreLane, and the IHP, SkyWater and GlobalFoundries
process communities. Their tools, public interfaces and data let us test
specific assumptions.

[Acknowledgements](acknowledgements.md) · [Knowledge lineage](lineage.md)

## Limits, citation and license

RustEDA is implemented in Rust. The project is independent of the Rust Project,
the Rust Foundation, tool authors and foundries. It has no foundry qualification.
Use the applicable verification flow before fabrication.

[Cite a revision](cite.md) · [Licenses and notices](licenses.md) · [Independence and sources](independence-and-sources.md)

</div>
