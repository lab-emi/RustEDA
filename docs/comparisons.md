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
The tables group runs by design and clock period. The file preserves
execution order. On narrow screens, swipe across a wide table or use
Tab to focus it and the left and right arrow keys to see more columns.

<!-- facts:clock_sweep -->
**36 attempts** produced 8 reports, 24 failures, 3 timeouts and 1 interruption. We assigned no scores.

RustEDA failed native timing checks in 12 of 12 runs. LibreLane logged 9 corner command errors and 3 missing Liberty options across 12 runs. The OpenROAD recipe produced 8 reports. A report can include negative slack and failed independent checks.

Each run used a budget of 12 threads and 900 seconds. Wall time covers the outer command, including whatever independent checks it reached. Peak RSS comes from the same command. A timeout can leave a routed design. The last column shows OpenROAD antenna nets before and after repair, RustEDA check counts or a LibreLane diagnostic. RustEDA lists all steps with errors in parentheses. The summary is the manufacturability report. It adds no check to the denominator. A dash means unavailable.

| IHP SHA-256 | Outcome | Wall s | MiB | Diagnostic |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | reported | 334.57 | 1796 | 5 → 0 antenna nets |
| **50 ns**<br>RustEDA | failed | 269.01 | 1210 | 16/17 passed (timing, summary) |
| **50 ns**<br>LibreLane | failed | 4.62 | 102 | Unknown command `define_corners` |
| **10 ns**<br>OpenROAD recipe | reported | 347.34 | 2337 | 8 → 1 antenna nets |
| **10 ns**<br>RustEDA | failed | 251.62 | 1441 | 14/17 passed (timing, IR drop, power grid, summary) |
| **10 ns**<br>LibreLane | failed | 4.63 | 99 | Unknown command `define_corners` |
| **5 ns**<br>OpenROAD recipe | reported | 397.45 | 2281 | 7 → 0 antenna nets |
| **5 ns**<br>RustEDA | failed | 345.73 | 1265 | 14/17 passed (timing, IR drop, power grid, summary) |
| **5 ns**<br>LibreLane | failed | 6.74 | 99 | Unknown command `define_corners` |

| IHP PicoRV32 | Outcome | Wall s | MiB | Diagnostic |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | timeout | 900.01 | — | 13 → 0 antenna nets |
| **50 ns**<br>RustEDA | failed | 407.46 | 1736 | 14/17 passed (LEC, routed LEC, timing, summary) |
| **50 ns**<br>LibreLane | failed | 8.16 | 129 | Unknown command `define_corners` |
| **10 ns**<br>OpenROAD recipe | reported | 626.25 | 3406 | 13 → 0 antenna nets |
| **10 ns**<br>RustEDA | failed | 264.39 | 2159 | 12/17 passed (LEC, routed LEC, timing, IR drop, power grid, summary) |
| **10 ns**<br>LibreLane | failed | 6.55 | 128 | Unknown command `define_corners` |
| **5 ns**<br>OpenROAD recipe | interrupted | — | — | Host restart during routing |
| **5 ns**<br>RustEDA | failed | 613.32 | 2201 | 11/17 passed (LEC, routed LEC, timing, IR drop, power grid, antenna, summary) |
| **5 ns**<br>LibreLane | failed | 8.73 | 132 | Unknown command `define_corners` |

| IHP AES | Outcome | Wall s | MiB | Diagnostic |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | timeout | 900.01 | — | 22 → 0 antenna nets |
| **50 ns**<br>RustEDA | failed | 424.76 | 2521 | 15/17 passed (timing, antenna, summary) |
| **50 ns**<br>LibreLane | failed | 24.82 | 695 | Unknown command `define_corners` |
| **10 ns**<br>OpenROAD recipe | reported | 608.35 | 3549 | 22 → 0 antenna nets |
| **10 ns**<br>RustEDA | failed | 349.69 | 2488 | 13/17 passed (timing, IR drop, power grid, antenna, summary) |
| **10 ns**<br>LibreLane | failed | 21.34 | 728 | Unknown command `define_corners` |
| **5 ns**<br>OpenROAD recipe | timeout | 900.01 | — | 26 → 2 antenna nets |
| **5 ns**<br>RustEDA | failed | 874.45 | 2603 | 14/17 passed (timing, IR drop, power grid, summary) |
| **5 ns**<br>LibreLane | failed | 19.48 | 721 | Unknown command `define_corners` |

| SKY130A SHA-256 | Outcome | Wall s | MiB | Diagnostic |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | reported | 514.82 | 2166 | 16 → 1 antenna nets |
| **50 ns**<br>RustEDA | failed | 174.18 | 1060 | 16/17 passed (timing, summary) |
| **50 ns**<br>LibreLane | failed | 1.90 | 88 | Missing `-liberty` at synthesis |
| **10 ns**<br>OpenROAD recipe | reported | 564.87 | 2104 | 16 → 1 antenna nets |
| **10 ns**<br>RustEDA | failed | 194.08 | 1085 | 14/17 passed (timing, IR drop, power grid, summary) |
| **10 ns**<br>LibreLane | failed | 1.68 | 89 | Missing `-liberty` at synthesis |
| **5 ns**<br>OpenROAD recipe | reported | 522.10 | 2929 | 14 → 1 antenna nets |
| **5 ns**<br>RustEDA | failed | 149.77 | 1050 | 14/17 passed (timing, IR drop, power grid, summary) |
| **5 ns**<br>LibreLane | failed | 1.70 | 88 | Missing `-liberty` at synthesis |

### Independent checks

Geometry and antenna columns count KLayout markers for IHP and Magic reports for SKY130A. Connectivity uses KLayout LVS or Netgen respectively. Yosys checks equivalence between mapped and routed netlists. That check does not cover RTL to mapped logic.

| IHP SHA-256 | Geometry | Antenna | LVS | Yosys |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 0 | 0 | pass | pass |
| **50 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **50 ns**<br>LibreLane | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 0 | 0 | pass | pass |
| **10 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **10 ns**<br>LibreLane | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | 0 | 0 | pass | pass |
| **5 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **5 ns**<br>LibreLane | — | — | — | — |

| IHP PicoRV32 | Geometry | Antenna | LVS | Yosys |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | — | — | — | — |
| **50 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **50 ns**<br>LibreLane | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 0 | 0 | pass | pass |
| **10 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **10 ns**<br>LibreLane | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | — | — | — | — |
| **5 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **5 ns**<br>LibreLane | — | — | — | — |

| IHP AES | Geometry | Antenna | LVS | Yosys |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | — | — | — | — |
| **50 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **50 ns**<br>LibreLane | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 0 | 0 | pass | pass |
| **10 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **10 ns**<br>LibreLane | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | — | — | — | — |
| **5 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **5 ns**<br>LibreLane | — | — | — | — |

| SKY130A SHA-256 | Geometry | Antenna | LVS | Yosys |
| --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 0 | 125 | fail | pass |
| **50 ns**<br>RustEDA | 0 | 0 | fail | pass |
| **50 ns**<br>LibreLane | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 0 | 116 | fail | pass |
| **10 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **10 ns**<br>LibreLane | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | 0 | 56 | fail | pass |
| **5 ns**<br>RustEDA | 0 | 0 | pass | pass |
| **5 ns**<br>LibreLane | — | — | — | — |

### Layout and timing measurements

Area is OpenROAD design area or RustEDA non-filler area. Setup and hold are the lowest OpenSTA slacks in ns across three corners. The last column shows the largest violation count for each limit across corners. Different limits can reach their maxima at different corners. Timeout rows include measurements completed before termination.

| IHP SHA-256 | Area µm² | Wire µm | Vias | Setup | Hold | Slew / cap / fanout |
| --- | --- | --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 129857.0 | 628194.7 | 70943 | 31.5363 | 0.0719 | 877 / 1279 / 1 |
| **50 ns**<br>RustEDA | 137422.7 | 580916.0 | 79771 | 35.5269 | 0.0864 | 691 / 944 / 0 |
| **50 ns**<br>LibreLane | — | — | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 129891.0 | 628085.9 | 70936 | -8.0855 | 0.1384 | 889 / 1297 / 1 |
| **10 ns**<br>RustEDA | 137422.7 | 580916.0 | 79771 | -4.4731 | 0.0864 | 691 / 944 / 0 |
| **10 ns**<br>LibreLane | — | — | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | 136198.0 | 638375.0 | 73140 | -9.0453 | 0.0824 | 703 / 1289 / 1 |
| **5 ns**<br>RustEDA | 137440.8 | 580718.1 | 79748 | -9.2275 | -0.1869 | 675 / 941 / 0 |
| **5 ns**<br>LibreLane | — | — | — | — | — | — |

| IHP PicoRV32 | Area µm² | Wire µm | Vias | Setup | Hold | Slew / cap / fanout |
| --- | --- | --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 234905.0 | 752716.9 | 112983 | 27.7355 | 0.1281 | 2833 / 1308 / 1 |
| **50 ns**<br>RustEDA | 241391.4 | 1089671.4 | 143198 | 26.2424 | 0.0980 | 2082 / 2097 / 0 |
| **50 ns**<br>LibreLane | — | — | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 234905.0 | 752716.9 | 112983 | -4.2645 | 0.1281 | 2833 / 1308 / 1 |
| **10 ns**<br>RustEDA | 241391.4 | 1089671.4 | 143198 | -5.7576 | 0.0980 | 2082 / 2097 / 0 |
| **10 ns**<br>LibreLane | — | — | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | — | — | — | — | — | — |
| **5 ns**<br>RustEDA | 239633.3 | 1087015.9 | 142602 | -9.5941 | -0.3047 | 2401 / 2104 / 0 |
| **5 ns**<br>LibreLane | — | — | — | — | — | — |

| IHP AES | Area µm² | Wire µm | Vias | Setup | Hold | Slew / cap / fanout |
| --- | --- | --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 297135.0 | 1295058.9 | 161420 | 31.1909 | 0.1125 | 2981 / 2883 / 4 |
| **50 ns**<br>RustEDA | 306526.6 | 1383665.2 | 172536 | 29.6863 | 0.1193 | 3468 / 2885 / 0 |
| **50 ns**<br>LibreLane | — | — | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 297135.0 | 1295058.9 | 161420 | -5.3354 | 0.1125 | 2981 / 2883 / 4 |
| **10 ns**<br>RustEDA | 306526.6 | 1383665.2 | 172536 | -6.3137 | 0.1193 | 3468 / 2885 / 0 |
| **10 ns**<br>LibreLane | — | — | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | 300642.0 | 1299813.3 | 161768 | -5.9098 | -0.1796 | 2195 / 2871 / 4 |
| **5 ns**<br>RustEDA | 301059.8 | 1376593.3 | 171628 | -10.7038 | -0.2450 | 3099 / 2885 / 0 |
| **5 ns**<br>LibreLane | — | — | — | — | — | — |

| SKY130A SHA-256 | Area µm² | Wire µm | Vias | Setup | Hold | Slew / cap / fanout |
| --- | --- | --- | --- | --- | --- | --- |
| **50 ns**<br>OpenROAD recipe | 77775.0 | 594660.3 | 65311 | 16.6235 | 0.3194 | 1059 / 106 / 0 |
| **50 ns**<br>RustEDA | 80278.2 | 638629.0 | 113308 | 22.0699 | 0.2315 | 2895 / 242 / 1 |
| **50 ns**<br>LibreLane | — | — | — | — | — | — |
| **10 ns**<br>OpenROAD recipe | 83200.0 | 599875.6 | 66803 | -13.9383 | -0.2975 | 968 / 103 / 0 |
| **10 ns**<br>RustEDA | 80028.0 | 638489.8 | 113309 | -17.3181 | -0.7412 | 3128 / 255 / 3 |
| **10 ns**<br>LibreLane | — | — | — | — | — | — |
| **5 ns**<br>OpenROAD recipe | 87227.0 | 603867.0 | 71556 | -19.0377 | -0.2251 | 1006 / 103 / 0 |
| **5 ns**<br>RustEDA | 80038.0 | 638490.6 | 113290 | -22.3283 | -1.2412 | 3119 / 256 / 2 |
| **5 ns**<br>LibreLane | — | — | — | — | — | — |
<!-- /facts:clock_sweep -->
