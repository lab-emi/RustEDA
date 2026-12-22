# RF gradient co-design

A numerical optimizer can use sensitivities from an electromagnetic model
to change layout geometry and then evaluate the resulting circuit in
simulation. A larger objective value can hide a worse result at a frequency
outside the passband.

## Read the trade-offs

<!-- facts:rf -->
| Simulated quantity | Initial | Final |
| --- | ---: | ---: |
| Amplifier forward gain at 28 GHz | 6.4092 dB | 17.1925 dB |
| Amplifier noise figure | 3.3173 dB | 2.1735 dB |
| Minimum stability factor K across the sweep | 62.7848 | 26.0356 |
| Filter center frequency | 25.5973 GHz | 27.9831 GHz |
| Filter rejection at 22 GHz | 35.7303 dB | 31.8451 dB |
| Filter rejection at 34 GHz | 47.1953 dB | 43.2219 dB |

The amplifier took 106 iterations. Gain rose and the noise figure fell, while the minimum stability factor decreased. The filter took 52 iterations. Its center moved closer to the target, but rejection fell by 3.89 dB at 22 GHz and also weakened at 34 GHz.
<!-- /facts:rf -->

The amplifier experiment couples passive geometry to a circuit model.
The board experiment adjusts resonator dimensions in a KiCad band-pass
filter. Compare the initial and final parameters in the
[amplifier summary](../../modules/RustEMS/examples/ihp_28ghz_lna_rsi/evolved/rsi_summary.json)
and [filter summary](../../modules/RustEMS/examples/kicad_28ghz_bpf_rsi/evolved/bpf_rsi_summary.json).

## Verify a proposed change

1. Freeze the port order, reference impedance, frequency grid, process
   stack and circuit model. Set a rejection floor before the search.
2. Check a sensitivity by perturbing one geometric parameter in both
   directions. Rerun the solver and compare the finite difference with
   the proposed gradient.
3. Re-evaluate the adjusted geometry, including frequencies outside the
   target band. Keep the original and updated responses together.
4. Review the [amplifier checks](../../modules/RustEMS/examples/ihp_28ghz_lna_rsi/evolved/signoff_receipt.json)
   and [filter checks](../../modules/RustEMS/examples/kicad_28ghz_bpf_rsi/evolved/bpf_signoff_receipt.json)
   for the external comparisons actually recorded. Repeat on the same
   inputs before drawing a conclusion about a new design.

These are simulations. The historical filenames use legacy project
terminology. The records contain no measurements from fabricated devices
and do not demonstrate tool self-improvement.
