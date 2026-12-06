# RustEDA flow engine

Internal implementation of `rusteda flow`, built with the RustEDA applications.
See the [root flow guide](../../../../docs/flows.md), the
[worker contract](../../../docs/flow/rusteda-worker.md) and the
[native step-graph executor](../../../docs/flow/native-executor.md) (`rusteda flow exec`).

The existing `rustlane.*` schema strings are retained solely for disk/receipt
compatibility. This crate does not publish a separate product or binary.

## Declarative RTL-to-GDS flow

`rusteda flow plan --config design.json` resolves the native tools and PDK
assets and prints the graph. Use the same output path for the plan and the
run to compare the resolved command lines.

```json
{
  "schema": "rusteda.design.v1",
  "design_name": "datapath",
  "rtl_files": ["rtl/datapath.sv"],
  "pdk": "sky130A",
  "clock_port": "clk",
  "clock_period_ns": 20,
  "macros": []
}
```

```sh
rusteda flow plan --config design.json --output build/datapath
rusteda flow run --config design.json --output build/datapath
rusteda flow run --config design.json -w build/datapath --from cts --to route
rusteda flow check report-wirelength --def build/datapath/artifacts/route/routed.def
```

Paths in the design file are relative to that file. PDK aliases are `ihp`,
`sky130`, and `gf180`. An explicit `pdk_root` takes precedence over
`PDK_ROOT` and `$HOME/pdks`. Tool paths come from `tools`, the repository's
release builds, or `PATH`. `top_module` defaults to `design_name`, and the
flow generates SDC when `sdc` is omitted. `reset_port` and `reset_ports`
identify RTL inputs. The RTL determines reset polarity and behavior.

Automatic sizing uses 24% target utilization on SKY130A and 35% on IHP SG13G2
and GF180MCU D before placement reserves space for taps, ties, clocks, and I/O.
Set `core_utilization` as a fraction or a percentage, or give `die_area` and
`core_area` in microns. Each macro entry supplies `master`, `lef`, `gds`,
and `liberty`. Optional `liberty_ss` and `liberty_ff` override its timing
views. `placements` maps each mapped macro instance name to an `origin_um`
pair and optional `orientation` (`N` or `FS`), and `pin_buses` maps
macro port names to Verilog ranges. Set `resize` or `layout_render` to
`true` to enable those stages. RustROAD checks the routed workspace for
antenna violations and attempts repairs before GDS export. Set
`close_antenna` to `false` to disable repairs. `limits.resources` holds file, parser,
time, and routing budgets. `limits` also accepts wirelength, pin
connectivity, core utilization, and IR drop thresholds.

Set `infer_sram` to `true`, or pass `--infer-sram` to
`flow plan --config` or `flow run --config`. RustSys writes its inference
manifest and functional models under `artifacts/synth/sram`. The
`compile_srams` stage compiles each distinct SRAM geometry with RustSRAM,
prepares its pins and physical views for the design, and records the
macro count and characterization mode. The estimated Liberty corners
support early timing and power analysis. The compile receipt records
`conservative_estimate` for these views. Use `sram_placements` to pin an
inferred instance by its RTL path, for example
`{"u_mem.mem":{"origin_um":[24,28],"orientation":"N"}}`. Other inferred
instances receive fixed placements and halos inside the core. The 1RW
binding supports output hold on writes and full-word write-first forwarding.
Read-first and masked write-first inference stops with a diagnostic when
the requested collision behavior exceeds the compiled port's capabilities.

Set `lint: true` to run RustSys lint before synthesis and `lec: true` to
compare both the synthesized and the routed netlists with the RTL. For LEC,
the flow expands a mapped copy of each compiled macro's functional Verilog
model into the proof netlist. The physical stages use the hard macro.

For routed simulation, add a `simulation` object.

```json
{
  "testbench": "tb.sv",
  "top": "tb",
  "sdf": "timing.sdf",
  "sdf_corner": "typ",
  "sdf_scope": "tb.dut",
  "vcd": "waves/design.vcd",
  "vcd_scope": "tb/dut"
}
```

The testbench and SDF are optional input paths relative to the config. With
no testbench, `top` defaults to the design top. `vcd` is optional and its
path is relative to `artifacts/sim`. The power stage uses the VCD when
`vcd_scope` is supplied or simulation runs the design top directly.

For automated hard-macro floorplanning, add a `macro_place` object:

```json
{
  "enabled": true,
  "halo_um": 8.0,
  "channel_um": 10.0,
  "peripheral_weight": 1.0,
  "seed": 42,
  "max_clusters": 128
}
```

When `macro_place.enabled` is `true`, the flow inserts a `macro_place` stage
immediately after `floorplan` invoking `rustroad macro-place` and feeds the
generated floorplan and physical configuration into `import_pdk`, `place`,
`route`, `check_density`, and `pdn`.

For declarative power-delivery network generation and validation (`rustroad.pdn.v1`),
add a `pdn` object:

```json
{
  "spec": "pdn.json",
  "validate_ir": true
}
```

When `pdn.spec` is set, the flow inserts a `pdn` stage invoking `rustroad pdn`
(passing `--power-report` when `validate_ir` is `true`, the default) and
surfaces the `pdn` verdict in `manufacturability.json` and `manufacturability.md`.

A plan prints recipe keys for stages whose inputs are still being built.
A run binds each receipt to the SHA-256 identities of its actual inputs,
outputs, and tool binaries. Repeat `--skip` or `--only` to select stages.
Steps outside the selection can supply previously verified artifacts.
The output contains `flow-receipt.json`, individual receipts in `steps`,
and the native reports and layout in `artifacts`.

The manufacturability JSON and Markdown include the RustROAD route check,
RustDRC main and process-order antenna checks on the final GDS, and RustLVS
comparison against the powered routed Verilog. LVS discovers the standard-cell
CDL or SPICE in `libs.ref/<scl>/`. Set `cell_cdl` to override that input.
A failed, unverified, or missing signoff check fails manufacturability.
The optional renderer includes the available DRC, antenna, and LVS overlays.

Referee mode also invokes the native executable specified by `tools.referee`
or found on `PATH` as `rusteda-referee`. It receives the PDK, root, top,
GDS, netlist, and SDC as explicit command arguments and returns a
`rusteda.referee.v1` object with a `checks` map. Each entry supplies
`passed` and `violations`. The report must include `drc` and `antenna`.

## Optional layout steps

Pin an executable as `tools.rustlayout` in the native manifest. Use
`LayoutRenderSpec` and `LayoutXorSpec` to build command steps and their
`stdout_artifacts` entries. Inputs may be pinned files (`{files:<handle>}`)
or layouts produced by an earlier step (`{output}/<path>`). PNG destinations
are relative to the run output. Add them to the manifest's `artifacts` map
to include their file identities in the run summary.

`rusteda flow exec --dry-run` shows the resolved command and receipt location.
Execution preserves the original JSON in `logs/<step>.stdout` and records its
verified fields in `step-receipts.json`. A malformed receipt or a reported
exact-DBU difference fails the step. A native workspace's custom
`tools.rustlayout` config value must resolve to the manifest's pinned
executable when the manifest includes that pin.
