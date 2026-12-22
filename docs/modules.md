# Tools and formats

The suite CLI runs a design flow and reads revisioned workspaces.
RustEDA Studio inspects selections and paths. The
[mixed-signal runner](mixed-signal.md) connects circuit and digital simulators.

| Module | What to use it for |
| --- | --- |
| [RustEDA-Common](../modules/RustEDA-Common/docs/index.md) | Parsers, integer units, revision storage and CLI diagnostics |
| [RustSys](../modules/RustSys/docs/index.md) | Synthesize a SystemVerilog subset, lint RTL and compare netlists |
| [RustSim](../modules/RustSim/docs/index.md) | Run four-state events, annotate SDF delays and record VCD traces |
| [RustROAD](../modules/RustROAD/docs/index.md) | Place cells, build clock trees, route nets and export GDS |
| [RustSTA](../modules/RustSTA/docs/index.md) | Read Liberty and SDC, apply parasitics and inspect timing paths |
| [RustRCX](../modules/RustRCX/docs/index.md) | Derive RC networks from DEF or GDS and export SPEF or SPICE |
| [RustDRC](../modules/RustDRC/docs/index.md) | Evaluate geometry and antenna rules with weighted halo tiles |
| [RustLVS](../modules/RustLVS/docs/index.md) | Compare extracted devices with schematic connectivity |
| [RustLayout](../modules/RustLayout/docs/index.md) | Explore GDSII and OASIS, edit layouts and compare geometry |
| [RustSchem](../modules/RustSchem/docs/index.md) | Edit schematics, run electrical checks and export netlists |
| [RustSpice](../modules/RustSpice/docs/index.md) | Solve circuit operating points, transients and AC responses |
| [RustEMS](../modules/RustEMS/docs/index.md) | Extract RF networks from layouts and board geometries |
| [RustSRAM](../modules/RustSRAM/docs/index.md) | Generate SRAM layouts, netlists and timing views |

Review [engine limits](engine-status.md) and the [shared contracts](shared-foundation.md)
before combining tools from different revisions.

![The shared foundation and the role of each engine](assets/rusteda-ecosystem.svg)

## Building companions

From the suite checkout, install the pinned Rust toolchain and initialize
submodules. For the digital flow, build companion executables into the
locations searched by the CLI.

```sh
for name in RustSys RustROAD RustDRC RustLVS RustRCX RustSTA RustSim
do
  binary=$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')
  (cd "modules/$name" && CARGO_TARGET_DIR="$PWD/../../.work/target/$name" cargo build --locked --release --bin "$binary") || exit 1
done
```

Use [the CLI guide](flows.md) to plan the run. Additional features may
require other companions. Inspect the selected commands before execution.
