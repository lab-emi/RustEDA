# Scoring a design loop

The evaluator has two jobs. Establish whether an attempt belongs in the
comparison, then measure its objective. A missing wire length of zero
would win a minimization contest. Use a null score until all gates pass.

## Freeze the task

Store the starting revision and allowed edit set outside the candidate's
workspace. Bind the input bytes, requested command, clock and SDC, PDK root
and revision, standard cells, macros, limits, tools, device, thread count,
provisional settings, lint, equivalence and verification mode. Define
endpoint exceptions and the sampling plan before the first result.
After the run, compare the effective configuration with the frozen one.

Use a separate operating-system identity or a read-only mount for evaluator
inputs. Give the candidate no access to the evaluator, reference reports or
artifact store. Do not execute a proposed script. Reconstruct the job from
a permitted change using an evaluator-owned command.

## Decide before comparing

| Observed state | Decision | Score |
| --- | --- | --- |
| Failed process, contradictory verdict, skipped proof, missing report or incomplete coverage | Ineligible | `null` |
| All native checks complete, independent checks unavailable | Unverified | `null` |
| Independent result contradicts the candidate or its hashes differ | Ineligible | `null` |
| All required checks pass on the same artifacts and policy | Eligible | The registered objective, in its declared unit |

The [counter evaluator](../../scripts/score_candidate.py) minimizes routed
wire length in micrometres. Its required set includes lint, both equivalence
proofs, netlist and pin checks, timing, power, IR drop, grid continuity,
density, layout, antenna, latch-up and LVS. It also checks the stage
sequence, report contents, artifact identities and manufacturing totals.

At every corner account for constrained and unconstrained endpoints, missing
limits and unevaluated pins. The example only permits its documented
disabled endpoints. A partial electrical verdict is ineligible. A future
task with a top-level I/O exception must specify the pins and denominator
before measuring it and report the excluded population separately.

## Check the finalists

Use an independent, isolated job for every proposed best and the preselected
sample. Match layout, policy, binary, PDK, deck and report digests for
geometry, antenna, connectivity and timing. A trusted controller must verify
raw reports before supplying these records to `evaluate`. The Python
function cannot authenticate an untrusted caller or isolate a process.

Keep one row per attempt with the seed, status, wall and CPU time, memory,
timeouts and retries. Compare costs only for equivalent design functions
and constraints. Different counter widths measure [throughput](../receipts.md#counter-throughput).
They do not compete for a best design.
