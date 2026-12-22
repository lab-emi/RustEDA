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
