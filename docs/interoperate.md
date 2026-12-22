# Use RustEDA with your tools

Start at the boundary you already trust. Keep the original file and record
a digest before converting it. Use a separate directory for each tool.

| If you have | Start with | Compare before continuing |
| --- | --- | --- |
| RTL and constraints | [Digital flow](flows.md) | Top module, resets, clock definitions, I/O delays and mapped equivalence |
| DEF, a mapped netlist and SPEF | [RustSTA](../modules/RustSTA/docs/index.md) | Liberty corner, name escaping, units and constrained endpoint counts |
| GDSII or OASIS | [Layout checks](check-layout.md) | Hierarchy, top cell, layer map, rule selection and marker coordinates |
| A SPICE or CDL netlist | [Analog guide](analog.md) | Model names, device pin order, supplies and operating point |
| A KiCad board and stackup | [PCB RF guide](pcb-rf.md) | Copper layers, port polarity, reference conductor and frequency grid |

## Hand a result to a second checker

For the [counter](first-chip.md), retain the routed netlist, extracted
parasitics, constraints and the exact libraries. Replay the same corner
in an independent timing tool. Before comparing slack, look for unmapped
instances and unconstrained pins. If the endpoint sets differ, save both
reports and reconcile the difference first.

To compare layout checks, open the same GDS in a viewer, confirm its database
unit and match a reported marker to a shape. Keep separate results for
each deck revision. The [comparison guide](comparisons.md) lists independent
tools and relevant settings. Install those tools and their process data
separately. The native run does not provide their verdicts.
