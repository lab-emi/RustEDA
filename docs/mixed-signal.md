# Mixed-signal simulation

Use RustSchem to prepare the circuit and digital connections. The
`rusteda-ams` executable coordinates RustSpice and RustSim, exchanging
threshold crossings and digital transitions. Declare the bridge thresholds,
supply levels, time units and initialization explicitly.

## Check the interface

```sh
.work/target/RustEDA/release/rusteda-ams --help
.work/target/RustEDA/release/rusteda-ams run --help
```

The global controls include `--format` and `--threads`. This executable has
no global `--device`, `-q` or `-v` option. Use a `rusteda.ams-run.v1`
manifest and check that all referenced models and stimuli resolve locally.

The [case directory](../benchmarks/mixed_signal/README.md) contains
project examples. Install process libraries, compact models and OSDI
modules separately. Preserve their versions and hashes along with the
waveforms. A virtual abstract can stand in for unfinished analog geometry
during exploration. It cannot establish physical completion.

## Measured bridge cost

The recorded `G2_ams_overhead_and_scale` case measured **3.82% idle**
and **11.11% active** overhead. A separate stress workload processed
**5,440,063 events in 357.5 ms**. These measurements depend on the stimulus
and crossing density. They do not predict the cost of a new circuit.

## Simulated waveforms

![SAR ADC mixed-signal simulation](benchmarks/sar-adc-mixed-waveform.png)

![Digitally assisted LDO load-step simulation](benchmarks/ldo-mixed-waveform.png)

Compare the simulated response with the matching reference model and
tolerances before using it in a design decision. See
[what changed in the campaign summary](errata.md).
