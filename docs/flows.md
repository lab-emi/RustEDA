---
title: Run an RTL-to-GDS Design Flow — Zero-Python Declarative DAG & Closure Loops
description: How RustEDA's zero-Python declarative rusteda.design.v1 RTL-to-GDS flow works across six stages and four iterative closure loops, with --verify native and --verify referee modes.
---

# Run an RTL-to-GDS Design Flow

RustEDA compiles raw **SystemVerilog-2017** to verified **GDSII** through a single declarative **`rusteda.design.v1`** flow (`rusteda flow run`) with **zero Python subprocesses**, **zero `sv2v`**, content-addressed step caching, and explicit native or external-referee signoff.

## Stages & Iterative Closure Loops

![Six-stage RustEDA RTL-to-GDS flowchart showing owning modules and all four iterative closure loops](assets/rusteda-rtl2gds-flow.svg)

| Stage | What Happens | Owning Module(s) | Repeats / Loop Behavior |
| --- | --- | --- | --- |
| **1. Front-End, Auto-SRAM &amp; LEC #1** | Raw SV-2017 lint (`rustsys lint`), synthesis (`rustsys synth`), optional behavioral memory inference (`--infer-sram` → `RustSRAM`), and post-synthesis formal LEC vs golden RTL. | `RustSys` + `RustSRAM` | Runs once; **`rustsys lec` executes 2×** (post-synthesis and post-route). |
| **2. Floorplan, Macro Place &amp; PDN** | Resolves die/core area and rows, optionally runs simulated-annealing auto macro placement (`macro_place`) with halos &amp; `cut-rows`, places well-taps, and generates single/multi-VDD PDN rings &amp; straps (`pdn`). | `RustROAD` | Single deterministic pass generating the exact-`i64` DBU physical canvas. |
| **3. Place, CTS &amp; Timing ECO** *(Loop 1)* | Electrostatic global + legal placement, clock-tree synthesis (CTS), incremental multi-corner TT/SS/FF STA (`Arc<TimingLib>`), and in-memory `resize` fixing setup, hold, max-cap, max-slew &amp; fanout DRVs. | `RustROAD` + `RustSTA` | **Repeats 2–4×** until pre-route timing &amp; DRVs close (`3.04×–3.15×` faster per ECO loop than cold reloads). |
| **4. Routing &amp; Antenna Closure** *(Loop 2)* | Congestion-aware global routing, multi-pass rip-up &amp; reroute detailed routing, process-order antenna checks, and diode/layer-jumper repair (`close-antenna`). | `RustROAD` | **Multi-pass rip-up &amp; reroute** + **antenna closure loop** until `0` routing/antenna violations. |
| **5. RCX, Signoff STA, Power &amp; IR/EM** *(Loop 3)* | 2.5D/3D parasitic extraction → IEEE 1481 SPEF, full signoff STA (CPPR, SI/crosstalk, CCS), VCD/SAIF power, and static/transient IR-drop + EM solve. | `RustRCX` + `RustSTA` + `RustROAD` | **Post-route ECO loop** if extracted SPEF or IR/EM flags a violation. |
| **6. GDSII Export &amp; Parallel Signoff** *(Loop 4)* | DBU-exact GDSII/LEF/fill streamout, then parallel checks: **LEC #2** (`RustSys`), gate+SDF sim (`RustSim` → feeds VCD back to Stage 5 Power/IR), fused single-parse `RustDRC` (`main` + `antenna` + `latchup` via `--suite-out`), `RustLVS`, and `RustLayout` XOR + heatmap overlays. | `RustROAD` + `RustDRC` + `RustLVS` + `RustSim` + `RustLayout` + `RustSys` | Runs in parallel (`--verify native` or `--verify referee`) → `manufacturability.json` &amp; `manufacturability.md` (full multi-design E2E closes in **`8.69–18.75 s`**, **`21.1×–28.9×`** same-host Apple M6 speedup, **`0% GPU`** empirically audited). |

## Quick Start: Declarative Zero-Python Flow (`rusteda.design.v1`)

```sh
# 1. Build the CLI and core pure-Rust RTL-to-GDS engines
./dev build RustEDA RustSys RustSTA RustROAD RustRCX RustDRC RustLVS RustLayout \
  --release --no-default-features --memory-mib 4096 --timeout 600

# 2. Inspect the config schema & pipeline stages, or generate a starter design.json
./rusteda flow schema
./rusteda flow steps
./rusteda flow init-config --name my_core --pdk ihp-sg13g2 --pdk-root "$PDK_ROOT" \
  --rtl rtl/my_core.sv --clock clk --period-ns 10 --lint --lec --layout-render --out design.json

# 3. Inspect the compiled DAG, input hashes, and step graph without running tools
./rusteda flow plan --config design.json --output .work/my-run --verify native --format text

# 4. Execute end-to-end with zero Python subprocesses (--device auto & --threads 0 default)
./rusteda flow run --config design.json --output .work/my-run --verify native --device auto --format text

# 5. Query read-only flow status & stage receipts (exits 0 even when inspecting a failed run)
./rusteda flow status --output .work/my-run --format text

# 6. Run the identical layout against external foundry referees (KLayout, Magic, Netgen, OpenSTA, ABC)
./rusteda flow run --config design.json --output .work/my-run --verify referee --format text
```

### Unified `--device` & `--threads` Propagation

All 12 engine binaries (across the 13 submodules including `RustEDA-Common`) plus `rusteda` / `rusteda-ams` share the same global accelerator policy (`--device <auto|cpu|gpu|metal|cuda>`, default **`auto`**, honoring `$RUSTEDA_DEVICE`) and worker-thread budget (`--threads <N>`, default `0` = all logical CPUs):

- Under **`--device auto`** (default), `rusteda-compute` performs lazy GPU probing (zero GPU init latency on CPU-only/small commands) and evaluates its calibrated 6-dimensional `HardwareProfile × WorkloadProfile` cost model — keeping all E2E RTL-to-GDS stages on `≤ 20k`-cell designs on multi-core CPU (**`0% GPU`**, empirically audited per step and bit-identical SHA-256 against `--device cpu`), automatically engaging Apple Silicon Metal or NVIDIA CUDA on large GPU-favorable standalone kernels (`≥ 250k`-node `ir-drop` PCG, `3d-fd`/`3d-bem`, `RustEMS` batched dense complex LU, `RustSpice` Ozaki-II FP64 &amp; large diode DF64 batch DC, multi-frame `wgpu` rendering), and **always falling back safely to pure-Rust CPU** whenever neither Metal nor CUDA is compiled or available.
- Passing an explicit **`--device cpu`** (or `gpu`/`metal`/`cuda`) on `rusteda flow run` propagates that override cleanly to every downstream engine step (including fused `rustdrc`) without duplicate flag injection.
- On PDKs whose Liberty files omit `default_max_fanout` (`sky130A`, `gf180mcuD`), auto-generated `design.sdc` emits `set_max_fanout 16 [current_design]` so resizer and `RustSTA` enforce real max-fanout DRV checking rather than accepting unconstrained `null` counts.

### RFIC Layout-EM Extraction &amp; Optimization (`rf-extract` / `rf-opt`)

`rusteda flow` also orchestrates the pure-Rust RFIC layout-EM loop defined by `rusteda-rf-contract`:

- `./rusteda flow rf-extract`: Cuts passive blocks from GDSII, validates via strict `RustLVS` (or explicitly reports `unchecked` under `--skip-lvs`), runs `RustRCX` + `RustEMS` with an atomic SHA-256-verified cache keyed by cell name, geometry, and solver version, and emits `rf_extracted` view manifests.
- `./rusteda flow rf-opt`: Chains `RustLayout` PCell geometry Jacobians, `RustEMS` reciprocal EM adjoints, and `RustSpice` `.hb`/`.sp` adjoints to optimize RF passives and matching networks end-to-end. See [RFIC PA Flow](../modules/RustSchem/docs/rfic-pa-flow.md).

### Optional Declarative Features in `design.json`

- `"infer_sram": true` (or `init-config --infer-sram`): Automatically infers behavioral SV-2017 memories into drawn `RustSRAM` hard macros (`24.6×–81.1×` fewer stdcells, `127.7×` lower VCD power on IHP SG13G2).
- `"macro_place": {"enabled": true, ...}`: Runs deterministic dataflow SA macro placement (`rustroad macro-place`) before PDK import and placement.
- `"pdn": {"spec": "pdn.json", "validate_ir": true}`: Generates and validates single- or multi-VDD PDNs (`rustroad.pdn.v1`) directly against multi-corner `ruststa power` reports.
- `"layout_render": true` (or `init-config --layout-render`): Renders a headless GDSII preview PNG via `RustLayout` (auto-selecting the fast Rayon CPU rasterizer for single-frame CLI rendering).
- Relative `--rtl` and `--pdk-root` paths passed to `rusteda flow init-config --out <dir>/design.json` are automatically rebased relative to `--out`'s parent directory, and `sta` summaries distinguish setup/hold timing closure from DRV-only findings (`max_transition`, `max_capacitance`, `max_fanout`).

## Workspace CLI & Native Step-Graph Executor (`rusteda flow exec`)

For revision-bound workspace sessions, `rusteda flow` also supports explicit workspace locking (`--base-rev`), JSONL event streaming (`--events`), and recovery:

```sh
# Auto-discover locally built RustEDA binaries and optional host tools (portable mode)
./rusteda tools configure
./rusteda tools verify

# (Optional) Enforce archived Linux OCI/overlay qualification pins:
# ./rusteda tools configure --strict-pins && ./rusteda tools verify --strict-pins

# Revisioned workspace session
./rusteda flow --workspace .work/counter init --base-rev empty --design counter --pdk sky130
./rusteda flow --workspace .work/counter run --base-rev rev0
./rusteda flow --workspace .work/counter report --summary-only

# Step-graph manifest dry-run & status
./rusteda flow exec --manifest compose/be/prefix-manifest.json --output run/output --dry-run
./rusteda flow exec-status --output run/output
```

Every workspace mutation rejects stale `--base-rev` revisions with `REVISION_CONFLICT`. After an interruption, run `recover --base-rev <current>` followed by `run --retry-failed --base-rev <new>`.

## Honest Reports & Verification Receipts

Reports retain source/tool/artifact SHA-256 identities, timing corners, wire models, unconstrained endpoint counts, `python_subprocesses`, and explicit `passed` / `failed` / `deviation_declared` / `unverified` verdicts. Missing host reference tools or exhausted budgets always emit `unverified`, never a silent pass.

See [Mixed-Signal Analog + Digital Flow](mixed-signal.md), [Executor Source](../apps/crates/apps/rusteda-flow/src/exec/mod.rs), [Qualification Scope](verification.md), and [RustROAD Physical Flow](../modules/RustROAD/docs/rtl2gds.md).
