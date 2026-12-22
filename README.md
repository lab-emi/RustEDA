<p align="center">
  <img src="docs/assets/rusteda-wordmark.svg" alt="RustEDA" width="360">
</p>

<!-- facts:intro -->
# Chip design with the checks inside the loop.

**Fast, deterministic verification inside the design loop. Independent reference checks outside it.**
<!-- /facts:intro -->

RustEDA is a collection of open-source chip design tools implemented in Rust.
Change a circuit, inspect the checks and decide whether to keep the edit.
Here's the first line from a real counter run.

<!-- facts:terminal -->
```text
RustEDA Flow [PASS] design=counter pdk=ihp-sg13g2 device=auto elapsed=1.92s
```

2026-12-22 · Apple M6 · Fresh output directory, installed tools and IHP process data.
<!-- /facts:terminal -->

[Run your first chip](examples/first-chip/) · [Use with an AI agent](docs/agents/index.md) · [What is checked, and what is not](docs/verification.md)

Research software · IHP SG13G2 and SKY130A end to end on small designs · GF180MCU D preview · No foundry qualification

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/rusteda-banner.svg">
  <img src="docs/assets/rusteda-banner.gif" alt="RTL passes through synthesis, placement, routing and timing checks before review" width="1200">
</picture>

## Try it

Start in a recursive checkout with the pinned Rust toolchain and Python
for the test harness. The first two commands work without a process design
kit (PDK). [Install the example's IHP data](examples/first-chip/README.md)
before the physical run. The native flow itself needs no Python.

```sh
sh examples/first-chip/build.sh cli
python3 scripts/audit_release.py first-chip --fixtures
sh examples/first-chip/build.sh companions
.work/target/RustEDA/release/rusteda flow run --config examples/first-chip/ihp.design.json --output .work/counter --verify native --format text
.work/target/RustEDA/release/rusteda flow run --config examples/first-chip/ihp.design.json --output .work/counter --skip lec --format text
```

Open `.work/counter/artifacts/export_gds/design.gds` after the first run.
The last command deliberately skips logic equivalence checking. Expect
`[PARTIAL]` and exit code 1. Inspect `.work/counter/flow-receipt.json` and
repeat the full run to restore coverage. [Recorded runs](benchmarks/first-chip.json)
include both outcomes and the cost of each cold stage.

## For agents and optimizers

Read the process exit code and typed JSON verdict together. Freeze the
evaluator and reject missing, skipped, partial, blocked or failed checks
before computing a score. Bind edits to `--base-rev` and reload on conflict.
Validate finalists with an independent tool. Keep them unverified if that
check is unavailable.

<!-- facts:rsi -->
This is groundwork for **[chip RSI](https://lab-emi.github.io/RustEDA/agents/)** (recursive self-improvement)—the loop in which AI helps design the chips that run AI. Today, automated loops can execute checked flows and numerical optimizers have improved two RF designs in simulation. Tool self-improvement and silicon-closed loops remain open research.
<!-- /facts:rsi -->

## What is checked, and what is not

<!-- facts:matrix -->
| Process | Native screening | Independent checks to run | Scope |
| --- | --- | --- | --- |
| IHP SG13G2 | 148 standard rules, 668 in the optional maximal profile | KLayout DRC and LVS, OpenSTA | Small designs end to end. Review timing exclusions. |
| SKY130A | 97 rules | Magic, Netgen, OpenSTA | Small designs end to end. Rule equivalence is unmeasured. |
| GF180MCU D | 103 rules | KLayout, Magic, Netgen | Preview. Routing and verification gaps remain. |
<!-- /facts:matrix -->

Rule counts describe entries in a deck. They do not measure agreement
with a foundry runset. Read the [coverage notes](docs/verification.md) and
the [counter's timing exclusions](docs/first-chip.md) before relying on
a passing result.

## The tools

| Tool | What to use it for | Inputs and outputs |
| --- | --- | --- |
| [RustEDA CLI, Flow and AMS](apps/docs/index.md) | Run digital and mixed-signal jobs | JSON, RTL, SPICE |
| [Studio](apps/docs/index.md) | Inspect design revisions and reports | Workspaces |
| [RustSys](modules/RustSys) | Synthesize RTL and check equivalence | SystemVerilog, Liberty |
| [RustSim](modules/RustSim) | Simulate digital events | Verilog, SDF, VCD |
| [RustROAD](modules/RustROAD) | Place, build clock trees and route | LEF, DEF, GDS |
| [RustSTA](modules/RustSTA) | Analyze setup and hold | Liberty, SDC, SPEF |
| [RustRCX](modules/RustRCX) | Extract parasitic networks | GDS, SPEF, SPICE |
| [RustDRC](modules/RustDRC) | Locate geometry violations | GDS, OASIS |
| [RustLVS](modules/RustLVS) | Compare layout and schematic devices | GDS, CDL, SPICE |
| [RustLayout](modules/RustLayout) | Inspect and edit mask geometry | GDS, OASIS |
| [RustSchem](modules/RustSchem) | Capture schematics and export netlists | RSchem, SPICE |
| [RustSpice](modules/RustSpice) | Simulate electrical circuits | SPICE, raw traces |
| [RustEMS](modules/RustEMS) | Extract electromagnetic responses | KiCad, Touchstone |
| [RustSRAM](modules/RustSRAM) | Compile memory macros | TOML, Liberty |
| [RustEDA-Common](modules/RustEDA-Common) | Share parsers and workspace types | RTL, timing data |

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

## Built on open silicon

We thank OpenROAD, Yosys, ABC, KLayout, Magic, Netgen, OpenSTA, ngspice
and LibreLane for tools and reference flows. IHP, SkyWater and
GlobalFoundries provide process data that makes open experiments possible.
[Acknowledgements](docs/acknowledgements.md) · [Knowledge lineage](docs/lineage.md) ·
[Third-party notices](THIRD_PARTY_NOTICES.md)

## Limits

Large placement experiments do not establish routing capacity.
The [recorded comparisons](docs/benchmarks/multi-design.md) cover small
designs at a relaxed clock. RustEDA has no measured silicon result or
foundry qualification. GF180MCU D remains a flow preview.

## Contribute, cite and license

[Contribute](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) ·
[Report privately](SECURITY.md) · [Citation](CITATION.cff) ·
[Cite a measurement](docs/cite.md) · [Apache license](LICENSE) · [NOTICE](NOTICE)

RustEDA is independent of the Rust Project, the Rust Foundation, foundries
and the tool projects named here. Names identify the projects and interfaces
discussed. No endorsement or trademark permission is claimed.
