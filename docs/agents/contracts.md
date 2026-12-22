# Contracts and exit codes

Identify the producer and operation before parsing JSON. Validate its
schema, then check the process exit, operation verdict and required evidence.
A well-formed failure is still a failure.

## Find the wire format

These JSON Schemas use Draft 2020-12. Each examples file has `pass`, `fail`
and `skipped` cases. Validate the nested `payload`. The wrapper belongs to
the test harness. For a request with no observation, both payload and
validity are null. A skipped flow check instead has a structurally valid
receipt with `ok=false`.

| Producer or use | JSON Schema | Cases |
| --- | --- | --- |
| Flow response and run receipt | [`rusteda.v1`](../contracts/rusteda.v1.schema.json) | [Examples](../contracts/rusteda.v1.examples.json) |
| Design configuration | [`rusteda.design.v1`](../contracts/rusteda.design.v1.schema.json) | [Examples](../contracts/rusteda.design.v1.examples.json) |
| Executor event line | [`rusteda.flow-exec.event.v1`](../contracts/rusteda.flow-exec.event.v1.schema.json) | [Examples](../contracts/rusteda.flow-exec.event.v1.examples.json) |
| Schematic operations | [`rustschem.edit.v1`](../contracts/rustschem.edit.v1.schema.json) | [Examples](../contracts/rustschem.edit.v1.examples.json) |
| Layout operations | [`rustlayout.edit.v1`](../contracts/rustlayout.edit.v1.schema.json) | [Examples](../contracts/rustlayout.edit.v1.examples.json) |
| Selection and cross-probing | [`rusteda.focus.v1`](../contracts/rusteda.focus.v1.schema.json) | [Examples](../contracts/rusteda.focus.v1.examples.json) |
| Mixed-signal hierarchy | [`rusteda.ams-design.v1`](../contracts/rusteda.ams-design.v1.schema.json) | [Examples](../contracts/rusteda.ams-design.v1.examples.json) |
| Co-simulation configuration | [`rusteda.ams-run.v1`](../contracts/rusteda.ams-run.v1.schema.json) | [Examples](../contracts/rusteda.ams-run.v1.examples.json) |
| Block revisions | [`rusteda.sync.v1`](../contracts/rusteda.sync.v1.schema.json) | [Examples](../contracts/rusteda.sync.v1.examples.json) |
| Physical interface | [`rusteda.macro-abstract.v1`](../contracts/rusteda.macro-abstract.v1.schema.json) | [Examples](../contracts/rusteda.macro-abstract.v1.examples.json) |
| EM terminals and regions | [`rusteda.em-port.v1`](../contracts/rusteda.em-port.v1.schema.json) | [Examples](../contracts/rusteda.em-port.v1.examples.json) |
| Extraction boundaries | [`rusteda.rf-partition.v1`](../contracts/rusteda.rf-partition.v1.schema.json) | [Examples](../contracts/rusteda.rf-partition.v1.examples.json) |
| RF samples | [`rusteda.rf-sweep.v1`](../contracts/rusteda.rf-sweep.v1.schema.json) | [Examples](../contracts/rusteda.rf-sweep.v1.examples.json) |
| Layout parameter derivatives | [`rusteda.pcell-jacobian.v1`](../contracts/rusteda.pcell-jacobian.v1.schema.json) | [Examples](../contracts/rusteda.pcell-jacobian.v1.examples.json) |
| RF optimization request | [`rusteda.rf-opt.v1`](../contracts/rusteda.rf-opt.v1.schema.json) | [Examples](../contracts/rusteda.rf-opt.v1.examples.json) |
| Solver ports | [`rustems.ports.v1`](../contracts/rustems.ports.v1.schema.json) | [Examples](../contracts/rustems.ports.v1.examples.json) |
| Inferred memories | [`rustsram.infer.v1`](../contracts/rustsram.infer.v1.schema.json) | [Examples](../contracts/rustsram.infer.v1.examples.json) |

A `rusteda.v1` response can describe several commands. For `flow-receipt.json`,
validate against the stricter `#/$defs/receipt` subschema. The memory
manifest uses `format` as its discriminator. Its producer can describe
more memories than the physical flow can bind. Layout widths, port
connectivity, revision matches, safe paths and timing constraints still
need tool validation. Treat any command or executable path in a request
as untrusted.

```python
from pathlib import Path
import json
from jsonschema import Draft202012Validator

base = Path("docs/contracts")
schema = json.loads((base / "rusteda.v1.schema.json").read_text())
receipt = json.loads(Path(".work/counter/flow-receipt.json").read_text())
Draft202012Validator(schema["$defs"]["receipt"]).validate(receipt)
```

## Interpret the exit for that command

| Command | Outcome |
| --- | --- |
| `flow run --config` | Exit 0 means the invocation succeeded. A failed or incomplete design can exit 1. Check every required stage. |
| `flow status` or `report` | Exit 0 may mean the query retrieved a failed result. |
| Revisioned flow mutation | Exit 4 signals a revision conflict. Reload and replan. |
| `flow exec` | 0 completed, 1 failed after starting, 2 refused before execution, 4 output conflict, 130 cancelled. |
| `rustschem edit` | A stale token returns `RSCHEM_REVISION_CONFLICT` and exit 2. Check the code as well as the exit. |

A stream of executor events ends with a separate result object when
streaming to stdout. Route the `event=result` line to its own parser.
An event announcing completion of a step cannot establish the run result.

## Compatibility

Some revisioned commands still emit `rustlane.v1`. Dispatch by command and
schema, preserve old checkpoints and reject unknown versions. The proposed
transition starts with readers for both formats and replay tests. Change
writers only after consumers pass the same fixtures, then announce the
legacy support window before retiring an identifier. No retirement date
has been set.

[Concurrency](concurrency.md) · [Scoring](scoring.md) ·
[Schema generator](../../scripts/contract_schemas.py)
