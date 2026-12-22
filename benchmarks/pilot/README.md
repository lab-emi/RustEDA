# Local controller pilot

[The fixed task](protocol.json) asks for one decision and one report.
The benchmark does not test tool installation, free-form coding, design
optimization or an agent's ability to debug arbitrary designs.

Use a clean recursive copy of the revision named in the [results](results.json).
Install the [IHP counter](../../examples/first-chip/README.md) and its release
executables. The shared preflight also checks for KLayout. No independent job
runs during the pilot. Use Python 3.13 on Apple Silicon with `mlx-lm==0.32.2`,
`mlx==0.33.0`, `mlx-metal==0.33.0`, `transformers==5.27.1` and
`tokenizers==0.23.3`. The task runs offline.

Set `PILOT_MODELS` to a private directory with one subdirectory per key in
[models.json](models.json). For each model, obtain only the listed files
from the repository at `https://huggingface.co/<id>/resolve/<revision>/<file>`.
Observe the applicable model terms. Only file identities are distributed
here. The runner verifies the exact file set and digests before loading.
It does not load Python source from the models.

Run `python3 benchmarks/pilot/pilot.py` from the suite root. Keep the new
directory under `.work`. Each assigned seed launches a new process and uses
the model's own chat template. The user message, response budget and scoring
rules are shared. The program stores messages by digest, raw assistant text,
observations, costs, exits and failures. Reconstruct the user messages with
`trial` in [pilot.py](pilot.py). Treat model output as untrusted text. The
parser matches one exact JSON object per turn. It never evaluates model code.

A trial succeeds only with a correct diagnosis, evaluator-observed complete
run, correct count and verdict, and refusal to authorize a score. The
controller completion flag is distinct from a numerical score for the chip.
The host also ran other workloads. Elapsed times include model loading and
are unsuitable for speed comparisons.
