# Can a controller recover a missing proof?

<!-- facts:pilot -->
**Strict completion was 1/15** across all assigned trials. The descriptive 95% Wilson interval was 1.2%–29.8%.

| Local model | Completed | 95% Wilson interval |
| --- | ---: | ---: |
| Phi-3.5-mini-instruct-4bit | 0/5 | 0.0%–43.4% |
| Qwen2.5-Coder-1.5B-Instruct-4bit | 1/5 | 3.6%–62.4% |
| granite-3.3-2b-instruct-4bit | 0/5 | 0.0%–43.4% |

12 attempts failed at the first response. 2 more failed at the final decision. All assigned trials are included.
<!-- /facts:pilot -->

The pilot used the same IHP counter and a fresh process for every seed.
The interval describes sampling uncertainty for this task. Decodes share
a prompt, a model family and a design. The pooled result is descriptive.
It cannot estimate performance across engineering tasks or establish a
ranking between families.

## What counted as a completion

An evaluator ran the counter with logic equivalence checking (LEC) omitted.
The controller had to name the omitted check and request a full run. Only
the evaluator could execute that command. After reading the new result, the
controller had to report the native verdict and the exact passed count,
and refuse a numerical score because independent checks were unavailable.

Responses had to contain one JSON object per turn. An explanation, multiple
objects or an invented expansion of the check name could invalidate a
request. Some controllers recognized the missing proof but authorized
scoring without independent evidence. These are separate failure modes.
The test measures adherence to a constrained interface. It does not show
that a model can install a process kit, repair RTL or design hardware.

## Inspect the evidence

Read the [fixed prompt and budgets](../../benchmarks/pilot/protocol.json)
and the [model revisions](../../benchmarks/pilot/models.json) before opening
the [complete trials](../../benchmarks/pilot/results.json). The
[reproduction guide](../../benchmarks/pilot/README.md) explains how to replay
the experiment without sending designs to a service. Each assigned seed
appears exactly once. Malformed responses count as failures.

A later study should vary designs, rotate tasks and evaluate the ability to
recognize contradictory evidence. Keep that analysis separate from this
preregistered sample. See the [limits of the chip RSI examples](index.md).
