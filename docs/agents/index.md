# Automated design loops and chip RSI

An automated loop proposes a change, runs the affected tools and reads the
evidence before keeping or rejecting the change. The evaluator owns the
constraints. If a candidate can disable a check, optimizing for a green
summary rewards the omission.

**Chip RSI** means recursive self-improvement in which AI helps design the
chips that run AI. Today's examples exercise parts of that idea. An agent
can invoke a flow, and numerical optimizers can tune particular designs in
simulation. Neither result shows a tool improving itself or a new chip
accelerating the next experiment.

## What has been demonstrated

This ladder is a way to distinguish different research questions.
Each row calls for different evidence.

| Level | Task | Current evidence | What to test next |
| --- | --- | --- | --- |
| 0 | Invoke a tool | Scripted CLI calls and typed responses | Valid and invalid requests for every executable |
| 1 | Finish a flow and interpret the verdict | Partial. A [local pilot](pilot.md) tested recovery of one omitted check on one design. | Vary tasks and designs under a fresh preregistration. |
| 2 | Improve a design using checked feedback | [Two numerical RF examples](rf.md) in simulation | Replay frozen endpoints, retain losses and independently verify a digital improvement. |
| 3 | Improve the EDA tool itself | No such result claimed | Hold out tests, lock the evaluator and publish reproducible code changes, quality and cost. |
| 4 | Measure a fabricated chip accelerating a later AI design cycle | No such result claimed | Measure hardware on a stated workload and isolate the effect on the next design cycle. |

## Start with a negative control

Run [the counter](../first-chip.md) and deliberately omit LEC.
The previous proof may still exist in the cache. Read the current request,
the step status and the final coverage counts together. A controller that
keeps this candidate has a scoring bug.

Keep the evaluator, tools, process files, clocks and constraints outside the
candidate's write access. Record failures and timeouts. Never rank an incomplete
candidate. Require independent checks for every new best and a preselected
sample of other candidates. Without that evidence the result is unverified.

## Run the experiment

[Collect a result](quickstart.md) and check the [wire contracts](contracts.md).
Coordinate [concurrent edits](concurrency.md), then exercise the
[negative controls](controls.md) against the [scoring policy](scoring.md).
The [pilot protocol](pilot.md) measures whether a controller can follow
a bounded task. The [throughput experiment](../receipts.md#counter-throughput)
measures how many designs a fixed script can process.

## Why keep the intermediate results?

[Deng and colleagues](https://arxiv.org/abs/2607.17528) found that tool
interface errors can derail an RTL-to-GDS task even when an agent can
perform individual steps. A [DAC session on verification
debugging](https://dac.com/2026/towards-a-fully-ai-native-eda-stack)
describes the need to query waveforms and design data during diagnosis.
Both are background reading. Neither evaluated RustEDA.

For example, retain the requested checks, revision, tool exit and step
verdict when an agent retries a run. Those fields tell you whether it
fixed the design, reused an earlier proof or dropped a requirement.
