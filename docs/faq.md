# Frequently asked questions

## Can I accept a layout based on native checks alone?

No. Native checks cover a subset of the rules. Confirm final candidates with independent reference tools.

## Can I start without process files?

Yes. Inspect the input schema and flow stages with the [compiled CLI](flows.md).
To map gates, route a layout or evaluate models, install the matching [process data](pdks.md).

## Which designs can run end to end?

Small digital examples have run on IHP SG13G2 and SKY130A. GF180MCU D is a
preview for this flow. A component result, such as a memory view or an
extracted network, has its own scope.

## Does the flow need Python?

The compiled native flow needs no Python during execution. The repository
launcher, setup tools, benchmark scripts and documentation build use Python.
Some external tools have their own runtime requirements.

## Is an exit code of zero enough for an optimizer?

No. A successful status query means it read the report. Require a successful
run, the expected input identities and complete required checks.
See [how to evaluate a candidate](verification.md).

## What happened to the speed and automation claims?

The [corrections](errata.md) explain the recipe differences, incomplete
checks, simulated targets and unequal agent tasks. The project keeps the
historical evidence for review.
