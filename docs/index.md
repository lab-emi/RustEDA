---
title: RustEDA
description: Open-source chip design tools in Rust, built for engineers and automated design loops.
---

<!-- facts:intro -->
# Chip design with the checks inside the loop.

**Fast, deterministic verification inside the design loop. Independent reference checks outside it.**
<!-- /facts:intro -->

RustEDA helps engineers and automated design loops decide whether to keep
an edit. Run a small design, inspect a failing step and compare candidates
under the same conditions.

<!-- facts:terminal -->
```text
RustEDA Flow [PASS] design=counter pdk=ihp-sg13g2 device=auto elapsed=1.92s
```

2026-12-22 · Apple M6 · Fresh output directory, installed tools and IHP process data.
<!-- /facts:terminal -->

[Run your first chip](first-chip.md){ .md-button .md-button--primary }
[Understand the checks](verification.md){ .md-button }

## Choose a starting point

| Task | Start here |
| --- | --- |
| Inspect the inputs without a PDK | [Native CLI and flow](flows.md) |
| Decide whether an automated edit is eligible | [AI and agents](agents/index.md) |
| Prepare a process library | [Technology data](pdks.md) |
| Work on one part of a design | [Tools and formats](modules.md) |
| Connect a digital controller to an analog circuit | [Mixed-signal simulation](mixed-signal.md) |
| Compare runtime with design quality | [Measurements and limitations](benchmarks.md) |

## How to decide whether to keep a change

Read the check statuses and coverage first. A fast run with a missing
equivalence check cannot answer whether an edit preserved the design.
Compare time, memory, area and routing costs only after confirming that
both runs did the required work.

Native checks cover a documented subset of each foundry rule deck.
Confirm final candidates with independent reference tools. RustEDA is
research software without foundry qualification. GF180MCU D is a preview.

[What Changed in Our Numbers](errata.md) · [Sources and independence](independence-and-sources.md)
