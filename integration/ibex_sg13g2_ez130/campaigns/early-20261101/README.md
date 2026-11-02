# Recorded early-check campaign

R20/R21 (2026-11-01) complete 129 steps and 16 gates in 472.2/472.6 seconds.
This directory records the selected step/dependency schedule. The source helpers
are `producer.py`, `qualify_native.py`, `tap_capture.py` and `foundry_first/` in
the parent integration directory. The conservative `native_flow.py` composer
continues to select the serial policy; this is an explicit campaign configuration,
not a new default or a turnkey recipe for other designs.

[schedule.json](schedule.json) preserves the measured commands, placeholders,
resource reservations and order. Its input/tool identities belong to the original
frozen recipe. A new run must prepare and pin its own complete manifest and exact
component controls, not reuse reports or blindly replace paths in a measured run.
Source builds and installation are outside the reported worker timer.

The opt-in policy execution is `early_maximal_same_immutable_gds`. Maximal starts
on the read-only `backend/tap-early.gds` while postroute and later independent
checks run under one 7168 MiB admission budget. The outer worker has an 8192 MiB
RAM cap. Byte equality with the final GDS and a clean foundry-first decision are
mandatory. A real resize or antenna repair rejects this schedule and requires a
fresh serial run. Stdout exports have independent per-file/aggregate byte caps;
commands retain deadlines and cleanup of their own process groups.

The measured setup uses spacing-aware density, target density 0.7, explicit
checkpoint retention at the evaluation horizon, Metal2 access, heuristic weight
2, via cost 1680 and RC detour 1.08. Frontend STA uses eight workers. These values
are recipe inputs, not library-specific engine heuristics.

## R20 recipe files

Five R20/R21 recipe inputs pinned in
[`inputs_frozen.json`](../../../../docs/benchmarks/evidence/ibex-20261101/R20-early-sta/gates/inputs_frozen.json)
differ from the run16 baseline (`native-physical-r20.json`,
`native-routing-r20.json`, `native_frontend_inputs_r20.py`,
`rc-estimate-policy-r20.json`, and `contract-r20.json`). The run16 files stay
intact for earlier receipts.

- `contract-r20.json` matches the T1 tap contract (`native_tap_max_gap_um: 30`,
  SHA-256 `96d227ad…`, 5,666 B).
- [r20_recipe.py](r20_recipe.py) supports `import`, `verify [--manifest]`, and
  `overlay --config --output`, accepting only exact SHA-256 and byte-length
  matches against the frozen pins.

[Native results and scope](https://lab-emi.github.io/RustEDA/benchmarks/) ·
[Portable evidence inventory](https://lab-emi.github.io/RustEDA/benchmarks/ibex-sg13g2-ez130-development.json)
