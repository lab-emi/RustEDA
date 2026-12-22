# Extract a board-level RF network

A branch-line coupler divides the input signal between two output ports.
Inspect the phase difference and isolation across the band. A single
center-frequency magnitude can conceal a shifted response.

## Run the fixture

Use [RustEMS](../modules/RustEMS/docs/index.md) from the suite root.
The board, port map and two-layer stackup must describe the same geometry.

```sh
job=$(mktemp -d .work/coupler.XXXXXX)
base=modules/RustEMS/fixtures/v02/kicad_28ghz_branchline_coupler
.work/target/RustEMS/release/rustems solve "$base.kicad_pcb" \
  --ports "$base.ports.json" --stackup ro4350b-2l --tier full-wave \
  --f-start-ghz 20 --f-stop-ghz 36 --points 9 --threads 2 \
  --out "$job/coupler.s4p" --format json
```

Use the [port map](../modules/RustEMS/fixtures/v02/kicad_28ghz_branchline_coupler.ports.json)
to identify the driven port and the order of the four terminals. Inspect
the frequency units and reference impedance in the Touchstone file.

## Compare a change

Keep stackup, conductors, port planes, mesh settings and frequencies fixed.
Inspect the complex response at matched samples, including the worst
difference outside the passband. If a geometric change also moves a port,
record that as a different extraction boundary.

A solver comparison measures agreement between models. To compare a
fabricated board, record the calibration, fixture removal and reference
plane used for measurement. See [RF co-design](agents/rf.md) for a
simulation example where improving one objective cost rejection elsewhere.
