# Using reference tools

Choose an external check that answers a specific question. Record its
version, inputs, flags, model files and exit status. Inspect disagreements
before using a result to select an edit.

| Question | Reference tools | Hold fixed |
| --- | --- | --- |
| Are the mapped gates equivalent to the RTL? | Yosys and ABC | Reset, initial-state assumptions, black boxes and proof depth |
| Does the trace match? | Icarus Verilog and vvp | Stimulus, time units, delay annotation and unknown handling |
| Do paths meet the constraints? | OpenSTA | Netlist, Liberty corner, SDC, parasitics and endpoints |
| Do the geometries match? | KLayout | Top cell, layers, integer units and layout revision |
| Where do rule checks disagree? | KLayout and Magic | Layout bytes, process revision and rule selection |
| Do the same devices connect? | Netgen or KLayout LVS | Extracted devices, normalization and schematic |
| Does the circuit response agree? | ngspice | Device models, stimulus, analysis settings and tolerance |

For a flow comparison, both candidates must meet the same constraints and
independent acceptance tests. For a checker comparison, use the same artifact
on both sides. A checker with fewer enabled rules can finish faster while
answering a narrower question.

The [historical implementation runs](benchmarks/multi-design.md) document
our OpenROAD-based recipe, including omitted work. See the
[corrections](errata.md) before citing those measurements.

## Matched-input clock sweep

We reran placement and routing from RTL at each clock period on a shared
Apple M6. **No design here has established timing closure or a speed
advantage across flows.** Read the checks below the run times. A report
means the harness returned measurements. A native failure can still have
a successful outer process and a layout for the external tools to inspect.

- A host restart interrupted the 5 ns PicoRV32 OpenROAD job during
  routing. We kept it in the denominator with unknown time and exit
  status. After checking the original checkpoint, tool hashes and
  inputs, we continued with the next job in the fixed order.
- Our OpenROAD recipe added slew and capacitance margins, clock-net repair
  and a second detailed route after antenna repair. OpenROAD warned that
  repair after detailed routing should use one iteration. The recipe
  requested five. Its own net count can differ from the external checker.
- LibreLane stopped before placement. The IHP runs encountered an unknown
  `define_corners` command at the OpenSTA step. The SKY130A runs lacked
  a Liberty argument during synthesis. These are failures of this tool
  combination. We cannot evaluate LibreLane layout quality from them.
- RustEDA used native checks plus external tools on the exported designs.
  A positive external setup slack does not clear a native STA failure.
  At 50 ns Netgen reported a mismatch for both SKY130A layouts. At
  10 ns and 5 ns only the RustEDA layouts matched. We have not isolated
  the cause of the mismatches.
- OpenSTA flagged the input delay applied to the clock port. Some SPEF
  references did not resolve and some power activity estimates failed to
  converge. We retained the warning counts and omitted power comparisons.
  The input SDC was identical within a point. Constraint interpretation,
  power grids, parasitic extraction and timing coverage can differ.

See the [protocol and reproduction steps](../benchmarks/fair/README.md)
and [every result including diagnostic hashes](../benchmarks/fair/results.json).
The rows below group the runs by design and period. The file preserves
execution order.

<!-- facts:clock_sweep -->
**36 attempts** produced 8 reports, 24 failures, 3 timeouts and 1 interruption. We assigned no scores.

RustEDA failed native timing checks in 12 of 12 runs. LibreLane logged 9 corner command errors and 3 missing Liberty options across 12 runs. The OpenROAD recipe produced 8 reports. A report can include negative slack and failed independent checks.

Each run used a budget of 12 threads and 900 seconds. Wall time covers the outer command, including whatever independent checks it reached. Peak RSS comes from the same command. A timeout can leave a routed design. The last column shows OpenROAD antenna nets before and after repair, native checks or a LibreLane diagnostic. A dash means unavailable.

| Design | ns | Run | Outcome | Wall s | MiB | Diagnostic |
| --- | --- | --- | --- | --- | --- | --- |
| IHP SHA-256 | 50 | OpenROAD recipe | reported | 334.57 | 1796 | 5 → 0 antenna nets |
| IHP SHA-256 | 50 | RustEDA | failed | 269.01 | 1210 | 16/17 native (sta, report_manufacturability) |
| IHP SHA-256 | 50 | LibreLane | failed | 4.62 | 102 | Unknown command `define_corners` |
| IHP SHA-256 | 10 | OpenROAD recipe | reported | 347.34 | 2337 | 8 → 1 antenna nets |
| IHP SHA-256 | 10 | RustEDA | failed | 251.62 | 1441 | 14/17 native (sta, ir_drop, check_power_grid, report_manufacturability) |
| IHP SHA-256 | 10 | LibreLane | failed | 4.63 | 99 | Unknown command `define_corners` |
| IHP SHA-256 | 5 | OpenROAD recipe | reported | 397.45 | 2281 | 7 → 0 antenna nets |
| IHP SHA-256 | 5 | RustEDA | failed | 345.73 | 1265 | 14/17 native (sta, ir_drop, check_power_grid, report_manufacturability) |
| IHP SHA-256 | 5 | LibreLane | failed | 6.74 | 99 | Unknown command `define_corners` |
| IHP PicoRV32 | 50 | OpenROAD recipe | timeout | 900.01 | — | 13 → 0 antenna nets |
| IHP PicoRV32 | 50 | RustEDA | failed | 407.46 | 1736 | 14/17 native (lec, lec_routed, sta, report_manufacturability) |
| IHP PicoRV32 | 50 | LibreLane | failed | 8.16 | 129 | Unknown command `define_corners` |
| IHP PicoRV32 | 10 | OpenROAD recipe | reported | 626.25 | 3406 | 13 → 0 antenna nets |
| IHP PicoRV32 | 10 | RustEDA | failed | 264.39 | 2159 | 12/17 native (lec, lec_routed, sta, ir_drop, check_power_grid, report_manufacturability) |
| IHP PicoRV32 | 10 | LibreLane | failed | 6.55 | 128 | Unknown command `define_corners` |
| IHP PicoRV32 | 5 | OpenROAD recipe | interrupted | — | — | Host restart during routing |
| IHP PicoRV32 | 5 | RustEDA | failed | 613.32 | 2201 | 11/17 native (lec, lec_routed, sta, ir_drop, check_power_grid, drc_antenna, report_manufacturability) |
| IHP PicoRV32 | 5 | LibreLane | failed | 8.73 | 132 | Unknown command `define_corners` |
| IHP AES | 50 | OpenROAD recipe | timeout | 900.01 | — | 22 → 0 antenna nets |
| IHP AES | 50 | RustEDA | failed | 424.76 | 2521 | 15/17 native (sta, drc_antenna, report_manufacturability) |
| IHP AES | 50 | LibreLane | failed | 24.82 | 695 | Unknown command `define_corners` |
| IHP AES | 10 | OpenROAD recipe | reported | 608.35 | 3549 | 22 → 0 antenna nets |
| IHP AES | 10 | RustEDA | failed | 349.69 | 2488 | 13/17 native (sta, ir_drop, check_power_grid, drc_antenna, report_manufacturability) |
| IHP AES | 10 | LibreLane | failed | 21.34 | 728 | Unknown command `define_corners` |
| IHP AES | 5 | OpenROAD recipe | timeout | 900.01 | — | 26 → 2 antenna nets |
| IHP AES | 5 | RustEDA | failed | 874.45 | 2603 | 14/17 native (sta, ir_drop, check_power_grid, report_manufacturability) |
| IHP AES | 5 | LibreLane | failed | 19.48 | 721 | Unknown command `define_corners` |
| SKY130A SHA-256 | 50 | OpenROAD recipe | reported | 514.82 | 2166 | 16 → 1 antenna nets |
| SKY130A SHA-256 | 50 | RustEDA | failed | 174.18 | 1060 | 16/17 native (sta, report_manufacturability) |
| SKY130A SHA-256 | 50 | LibreLane | failed | 1.90 | 88 | Missing `-liberty` at synthesis |
| SKY130A SHA-256 | 10 | OpenROAD recipe | reported | 564.87 | 2104 | 16 → 1 antenna nets |
| SKY130A SHA-256 | 10 | RustEDA | failed | 194.08 | 1085 | 14/17 native (sta, ir_drop, check_power_grid, report_manufacturability) |
| SKY130A SHA-256 | 10 | LibreLane | failed | 1.68 | 89 | Missing `-liberty` at synthesis |
| SKY130A SHA-256 | 5 | OpenROAD recipe | reported | 522.10 | 2929 | 14 → 1 antenna nets |
| SKY130A SHA-256 | 5 | RustEDA | failed | 149.77 | 1050 | 14/17 native (sta, ir_drop, check_power_grid, report_manufacturability) |
| SKY130A SHA-256 | 5 | LibreLane | failed | 1.70 | 88 | Missing `-liberty` at synthesis |

### Independent checks

Geometry and antenna columns count KLayout markers for IHP and Magic reports for SKY130A. Connectivity uses KLayout LVS or Netgen respectively. Yosys checks equivalence between mapped and routed netlists. That check does not cover RTL to mapped logic.

| Design | ns | Run | Geometry | Antenna | LVS | Yosys |
| --- | --- | --- | --- | --- | --- | --- |
| IHP SHA-256 | 50 | OpenROAD recipe | 0 | 0 | pass | pass |
| IHP SHA-256 | 50 | RustEDA | 0 | 0 | pass | pass |
| IHP SHA-256 | 50 | LibreLane | — | — | — | — |
| IHP SHA-256 | 10 | OpenROAD recipe | 0 | 0 | pass | pass |
| IHP SHA-256 | 10 | RustEDA | 0 | 0 | pass | pass |
| IHP SHA-256 | 10 | LibreLane | — | — | — | — |
| IHP SHA-256 | 5 | OpenROAD recipe | 0 | 0 | pass | pass |
| IHP SHA-256 | 5 | RustEDA | 0 | 0 | pass | pass |
| IHP SHA-256 | 5 | LibreLane | — | — | — | — |
| IHP PicoRV32 | 50 | OpenROAD recipe | — | — | — | — |
| IHP PicoRV32 | 50 | RustEDA | 0 | 0 | pass | pass |
| IHP PicoRV32 | 50 | LibreLane | — | — | — | — |
| IHP PicoRV32 | 10 | OpenROAD recipe | 0 | 0 | pass | pass |
| IHP PicoRV32 | 10 | RustEDA | 0 | 0 | pass | pass |
| IHP PicoRV32 | 10 | LibreLane | — | — | — | — |
| IHP PicoRV32 | 5 | OpenROAD recipe | — | — | — | — |
| IHP PicoRV32 | 5 | RustEDA | 0 | 0 | pass | pass |
| IHP PicoRV32 | 5 | LibreLane | — | — | — | — |
| IHP AES | 50 | OpenROAD recipe | — | — | — | — |
| IHP AES | 50 | RustEDA | 0 | 0 | pass | pass |
| IHP AES | 50 | LibreLane | — | — | — | — |
| IHP AES | 10 | OpenROAD recipe | 0 | 0 | pass | pass |
| IHP AES | 10 | RustEDA | 0 | 0 | pass | pass |
| IHP AES | 10 | LibreLane | — | — | — | — |
| IHP AES | 5 | OpenROAD recipe | — | — | — | — |
| IHP AES | 5 | RustEDA | 0 | 0 | pass | pass |
| IHP AES | 5 | LibreLane | — | — | — | — |
| SKY130A SHA-256 | 50 | OpenROAD recipe | 0 | 125 | fail | pass |
| SKY130A SHA-256 | 50 | RustEDA | 0 | 0 | fail | pass |
| SKY130A SHA-256 | 50 | LibreLane | — | — | — | — |
| SKY130A SHA-256 | 10 | OpenROAD recipe | 0 | 116 | fail | pass |
| SKY130A SHA-256 | 10 | RustEDA | 0 | 0 | pass | pass |
| SKY130A SHA-256 | 10 | LibreLane | — | — | — | — |
| SKY130A SHA-256 | 5 | OpenROAD recipe | 0 | 56 | fail | pass |
| SKY130A SHA-256 | 5 | RustEDA | 0 | 0 | pass | pass |
| SKY130A SHA-256 | 5 | LibreLane | — | — | — | — |

### Layout and timing measurements

Area is OpenROAD design area or RustEDA non-filler area. Setup and hold are the lowest OpenSTA slacks in ns across three corners. The last column shows the largest violation count for each limit across corners. Different limits can reach their maxima at different corners. Timeout rows include measurements completed before termination.

| Design | ns | Run | Area µm² | Wire µm | Vias | Setup | Hold | Slew / cap / fanout |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| IHP SHA-256 | 50 | OpenROAD recipe | 129857.0 | 628194.7 | 70943 | 31.5363 | 0.0719 | 877 / 1279 / 1 |
| IHP SHA-256 | 50 | RustEDA | 137422.7 | 580916.0 | 79771 | 35.5269 | 0.0864 | 691 / 944 / 0 |
| IHP SHA-256 | 50 | LibreLane | — | — | — | — | — | — |
| IHP SHA-256 | 10 | OpenROAD recipe | 129891.0 | 628085.9 | 70936 | -8.0855 | 0.1384 | 889 / 1297 / 1 |
| IHP SHA-256 | 10 | RustEDA | 137422.7 | 580916.0 | 79771 | -4.4731 | 0.0864 | 691 / 944 / 0 |
| IHP SHA-256 | 10 | LibreLane | — | — | — | — | — | — |
| IHP SHA-256 | 5 | OpenROAD recipe | 136198.0 | 638375.0 | 73140 | -9.0453 | 0.0824 | 703 / 1289 / 1 |
| IHP SHA-256 | 5 | RustEDA | 137440.8 | 580718.1 | 79748 | -9.2275 | -0.1869 | 675 / 941 / 0 |
| IHP SHA-256 | 5 | LibreLane | — | — | — | — | — | — |
| IHP PicoRV32 | 50 | OpenROAD recipe | 234905.0 | 752716.9 | 112983 | 27.7355 | 0.1281 | 2833 / 1308 / 1 |
| IHP PicoRV32 | 50 | RustEDA | 241391.4 | 1089671.4 | 143198 | 26.2424 | 0.0980 | 2082 / 2097 / 0 |
| IHP PicoRV32 | 50 | LibreLane | — | — | — | — | — | — |
| IHP PicoRV32 | 10 | OpenROAD recipe | 234905.0 | 752716.9 | 112983 | -4.2645 | 0.1281 | 2833 / 1308 / 1 |
| IHP PicoRV32 | 10 | RustEDA | 241391.4 | 1089671.4 | 143198 | -5.7576 | 0.0980 | 2082 / 2097 / 0 |
| IHP PicoRV32 | 10 | LibreLane | — | — | — | — | — | — |
| IHP PicoRV32 | 5 | OpenROAD recipe | — | — | — | — | — | — |
| IHP PicoRV32 | 5 | RustEDA | 239633.3 | 1087015.9 | 142602 | -9.5941 | -0.3047 | 2401 / 2104 / 0 |
| IHP PicoRV32 | 5 | LibreLane | — | — | — | — | — | — |
| IHP AES | 50 | OpenROAD recipe | 297135.0 | 1295058.9 | 161420 | 31.1909 | 0.1125 | 2981 / 2883 / 4 |
| IHP AES | 50 | RustEDA | 306526.6 | 1383665.2 | 172536 | 29.6863 | 0.1193 | 3468 / 2885 / 0 |
| IHP AES | 50 | LibreLane | — | — | — | — | — | — |
| IHP AES | 10 | OpenROAD recipe | 297135.0 | 1295058.9 | 161420 | -5.3354 | 0.1125 | 2981 / 2883 / 4 |
| IHP AES | 10 | RustEDA | 306526.6 | 1383665.2 | 172536 | -6.3137 | 0.1193 | 3468 / 2885 / 0 |
| IHP AES | 10 | LibreLane | — | — | — | — | — | — |
| IHP AES | 5 | OpenROAD recipe | 300642.0 | 1299813.3 | 161768 | -5.9098 | -0.1796 | 2195 / 2871 / 4 |
| IHP AES | 5 | RustEDA | 301059.8 | 1376593.3 | 171628 | -10.7038 | -0.2450 | 3099 / 2885 / 0 |
| IHP AES | 5 | LibreLane | — | — | — | — | — | — |
| SKY130A SHA-256 | 50 | OpenROAD recipe | 77775.0 | 594660.3 | 65311 | 16.6235 | 0.3194 | 1059 / 106 / 0 |
| SKY130A SHA-256 | 50 | RustEDA | 80278.2 | 638629.0 | 113308 | 22.0699 | 0.2315 | 2895 / 242 / 1 |
| SKY130A SHA-256 | 50 | LibreLane | — | — | — | — | — | — |
| SKY130A SHA-256 | 10 | OpenROAD recipe | 83200.0 | 599875.6 | 66803 | -13.9383 | -0.2975 | 968 / 103 / 0 |
| SKY130A SHA-256 | 10 | RustEDA | 80028.0 | 638489.8 | 113309 | -17.3181 | -0.7412 | 3128 / 255 / 3 |
| SKY130A SHA-256 | 10 | LibreLane | — | — | — | — | — | — |
| SKY130A SHA-256 | 5 | OpenROAD recipe | 87227.0 | 603867.0 | 71556 | -19.0377 | -0.2251 | 1006 / 103 / 0 |
| SKY130A SHA-256 | 5 | RustEDA | 80038.0 | 638490.6 | 113290 | -22.3283 | -1.2412 | 3119 / 256 / 2 |
| SKY130A SHA-256 | 5 | LibreLane | — | — | — | — | — | — |
<!-- /facts:clock_sweep -->
