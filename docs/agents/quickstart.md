# Run the counter from a controller

Start with [the first chip](../first-chip.md) and its pinned IHP inputs.
Keep the checkout, process data and built executables under evaluator control.
A controller can choose a candidate ID from an approved list. It does not
supply paths, commands or check settings.

## Collect the command result

Run this Python example from the suite root after building the companions.
Each invocation gets its own directory. An interrupted or timed-out job
needs a separate failure record. Stop its process group before reusing a worker.

```python
from pathlib import Path
import json
import subprocess
import tempfile

job = Path(tempfile.mkdtemp(dir=".work"))
command = [
    ".work/target/RustEDA/release/rusteda", "flow", "run",
    "--config", "examples/first-chip/ihp.design.json",
    "--output", str(job / "output"), "--verify", "native", "--format", "json",
]
with (job / "out").open("wb") as out, (job / "err").open("wb") as err:
    result = subprocess.run(command, stdout=out, stderr=err, timeout=120)
(job / "exit").write_text(str(result.returncode))
receipt = json.loads((job / "out").read_bytes())
if result.returncode != 0 or receipt.get("ok") is not True:
    raise SystemExit("Reject this attempt and retain the evidence")
print("Inspect the artifacts and coverage in", job)
```

This example only collects evidence. A zero exit permits inspection.
It grants no score. The [complete runner](../../benchmarks/loop/run.py)
also bounds subprocess groups, verifies the policy, checks artifact hashes
and records external screening separately.

## Check the failure path

Use a fresh job and append `["--skip", "lec"]` to the fixed command in
a **test copy** of the evaluator. Expect a nonzero exit, an incomplete
summary and `lec` among the skipped checks. Preserve that attempt.
The [contracts](contracts.md) explain why a successful report query
cannot repair a failed design.

Use a separate workspace for each writer. Shared revisioned edits use
[optimistic concurrency](concurrency.md). For deterministic comparisons,
freeze tool and input hashes, clock, threads and device. Compare the
resulting layout and evidence independently of paths and elapsed time.
