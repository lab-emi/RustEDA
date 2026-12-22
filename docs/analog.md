# Analog and RF simulation

Separate connectivity from the device model. You can inspect a schematic
and simulate a resistor network before installing any foundry transistors.
Build [RustSchem and RustSpice](modules.md#building-companions) and run
the following from the suite root.

```sh
sheet=modules/RustSchem/fixtures/canonical/diff_amp.rschem
.work/target/RustSchem/release/rustschem inspect "$sheet" --format json
```

Check the sheet revision, instance references and supply connections.
Use the same revision when [submitting an edit](agents/concurrency.md).
Inspect pin order and model names in the exported netlist before simulation.

## Check an operating point

This separate circuit has two equal resistors across a one-volt supply.
The expected midpoint is half the input voltage.

```sh
job=$(mktemp -d .work/analog.XXXXXX)
printf '%s\n' 'Resistor divider' 'V1 in 0 1' 'Rtop in out 1k' \
  'Rbot out 0 1k' '.op' '.end' > "$job/divider.sp"
.work/target/RustSpice/release/rustspice run "$job/divider.sp" --format json
```

The JSON summary identifies the analysis and solver. Replace `--format json`
with `--format text` to see `V(out) = 0.500000000 V`. For a real amplifier,
supply the model files, includes and any compiled device modules from the
[process installation](pdks.md). Record the corner and operating temperature.

## Add an RF network

Use [RustEMS](../modules/RustEMS/docs/index.md) to extract the passive
network. Match port order and reference impedances before reconnecting
it to the active circuit. Account for each conductor once when combining
EM data and parasitic extraction. Review gain, stability and off-band
rejection together in the [RF examples](agents/rf.md).
