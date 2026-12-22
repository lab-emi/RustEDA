# Diagnose a failing run

Keep the output directory from the failing invocation. Save its process exit
and stderr before issuing a new command. A report query describes evidence
that already exists.

## Find the first failing step

After the [omitted-proof exercise](first-chip.md#make-a-check-fail), run

```sh
python3 - <<'PY'
import json
from pathlib import Path
run = json.loads(Path(".work/counter/flow-receipt.json").read_text())
print("run", run["ok"], run.get("error"))
for row in run["steps"]:
    verdict = (row.get("evidence") or {}).get("verdict")
    if row["status"] not in ("completed", "cached") or verdict != "passed":
        print(row["step"], row["status"], verdict, row.get("receipt"))
PY
```

Read `status` before a cached verdict. A previously valid LEC result can
remain on disk when the current request skips that step. Restore the full
command and confirm that the new coverage includes both equivalence checks.

## Choose a repair

| Symptom | Inspect | Next action |
| --- | --- | --- |
| No receipt | Exit, stderr, input paths and selected binaries | Run the [configuration preview](first-chip.md#preview-without-a-process-kit). |
| Equivalence failed | Compared tops, state mapping and counterexample | Reduce the RTL to the smallest reproducer. Preserve the failing pair. |
| Timing incomplete | Disabled endpoints, missing limits and clocks | Repair the model or constraints and revalidate the candidate set. |
| Physical markers | Rule ID, layer and bounding box | Open the [layout](check-layout.md) and inspect neighboring shapes. |
| Missing external tool | Pinned executable and process revision | Record an unverified outcome. Leave the score null. |

If a run timed out, do not silently reuse the same attempt number.
Record resource consumption and any change to the time budget.
