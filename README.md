<p align="center">
  <img src="docs/assets/rusteda-wordmark.svg" alt="RustEDA" width="360">
</p>

# Chip design with the checks inside the loop.

**Fast, deterministic verification inside the design loop. Independent reference checks outside it.**

RustEDA is a collection of open-source chip design tools implemented in Rust.
Engineers and automated design loops can make an edit, run the affected checks
and examine the evidence before keeping the change.

[Run a design](docs/flows.md) · [Check coverage](docs/verification.md) · [Read the corrections](docs/errata.md)

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/rusteda-banner.svg">
  <img src="docs/assets/rusteda-banner.gif" alt="RTL passes through synthesis, placement, routing and timing checks before review" width="1200">
</picture>

## Start without a PDK

From a recursive checkout with the pinned Rust toolchain, build the headless
CLI and inspect the supported inputs and stages.

```sh
(cd apps && CARGO_TARGET_DIR="$PWD/../.work/target/RustEDA" cargo build --locked --release --no-default-features --bin rusteda)
.work/target/RustEDA/release/rusteda flow schema
.work/target/RustEDA/release/rusteda flow steps
```

Physical implementation needs the matching [PDK and libraries](docs/pdks.md)
and [companion tools](docs/modules.md). The compiled native flow needs no
Python during execution. The repository launcher, setup tools and docs
build use Python.

## Inspect the result

Check both the exit status and the JSON receipt. Reject a candidate if a
required check was skipped or partially evaluated. Keep the RTL, constraints,
rule profiles and tool versions fixed when comparing alternatives.
Use independent reference tools on the finalists.

IHP SG13G2 and SKY130A support small digital examples. GF180MCU D is a
preview. Native checks cover only part of each process rule set. RustEDA is
research software without foundry qualification or measured chip results.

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

## Explore the project

- [Tools and formats](docs/modules.md) and [mixed-signal simulation](docs/mixed-signal.md)
- [Benchmark scope](docs/benchmarks.md) and [historical comparisons](docs/benchmarks/multi-design.md)
- [Development](docs/development.md), [license](LICENSE), [notice](NOTICE) and [third-party contributions](THIRD_PARTY_NOTICES.md)
- [Sources and independence](docs/independence-and-sources.md)

RustEDA is independent of the Rust Project, the Rust Foundation, foundries
and the tool projects named here. Names identify the projects and interfaces
discussed. No endorsement or trademark permission is claimed.
