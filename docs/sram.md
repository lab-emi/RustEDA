# Compile an SRAM macro

Choose the read behavior before choosing the layout. A design that reads
during a write can observe a different value when replaced with a macro.
Review the inferred memory's mask, clock and read policy before binding it.

## Inspect a specification

Build [RustSRAM](../modules/RustSRAM/docs/index.md) and generate a
specification in a fresh directory.

```sh
job=$(mktemp -d .work/memory.XXXXXX)
sram=.work/target/RustSRAM/release/rustsram
"$sram" init-spec --pdk ihp-sg13g2 --words 64 --bits 8 \
  --ports 1rw --column-mux 4 --out "$job/spec.toml"
cat "$job/spec.toml"
```

The column mux packs multiple logical words into one physical row.
Confirm the row and column counts before setting the floorplan.
Generation of the specification alone provides no electrical or physical checks.

## Connect it to the flow

1. Obtain the matching [process views](pdks.md#sram-collateral). Check
   the GDS, abstract, cell name and timing views against one revision.
2. Inspect the [inference manifest](agents/contracts.md). RustSys can
   describe several port arrangements. The digital binder currently
   requires synchronous single-port memory. It accepts `no_change`
   or unmasked `write_first` under its defined conditions.
3. Check address width, mask granularity, bus order and pin directions.
   A matching capacity alone is insufficient.
4. Reserve the placement and routing halo. Verify the assembled design
   with the real macro views and the intended timing corner.

See the [flow binding checks](../apps/crates/apps/rusteda-flow/src/design_flow/sram.rs)
before enabling inference. Preserve the original RTL and compare behavior
including write cycles.
