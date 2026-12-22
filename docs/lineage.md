# Knowledge lineage

A method can have a long history even when the code is new. These are
starting points for understanding each problem. They describe families
of techniques and interface conventions. Consult each tool's guide and
tests to establish its implemented subset.

## Languages, logic and timing

| Tool | Background | What to check |
| --- | --- | --- |
| [RustEDA-Common](shared-foundation.md) | Pratt expression parsing, IEEE 1800 and 1364, Liberty and SDC | The [shared specifications](../modules/RustEDA-Common/docs/specs) define the consumer contracts. A language edition in the bibliography does not imply full support. |
| [RustSys](../modules/RustSys/docs/index.md) | Tseitin encoding, conflict-driven SAT solving, FRAIG reduction and sequential induction | Distinguish a counterexample from an unfinished proof. Yosys, ABC and SBY are separate tools. |
| [RustSim](../modules/RustSim/docs/index.md) | Four-state event simulation and the IEEE 1497 SDF subset | Compare scheduling, timescale and unknown-state handling against the reference stimulus. |
| [RustSTA](../modules/RustSTA/docs/index.md) | Elmore delay, Dartu effective capacitance, NLDM and CCS models, common-path pessimism removal and IEEE 1481 SPEF | Compare the constrained endpoint set, corner, parasitics and supported library tables before comparing slack. |

## Physical implementation and verification

| Tool | Background | What to check |
| --- | --- | --- |
| [RustROAD](../modules/RustROAD/docs/index.md) | Electrostatic placement in ePlace and RePlAce, Abacus legalization, deferred-merge embedding for clock trees, A* and negotiated congestion | Match optimization effort and repair settings. OpenROAD is an external reference. |
| [RustLayout](../modules/RustLayout/docs/index.md) | GDSII and OASIS hierarchy, Hilbert ordering for spatial locality, parameterized cells | Check exact geometry separately from image comparisons with KLayout. |
| [RustDRC](../modules/RustDRC/docs/index.md) | Sweep lines, integer geometry for octilinear edges, halo clipping and weighted tile scheduling | Check boundary ownership and compare rule semantics on positive and negative controls. |
| [RustLVS](../modules/RustLVS/docs/index.md) | One-dimensional Weisfeiler–Leman refinement and backtracking | Review device reductions, pin equivalences and unmatched nets against the extraction setup. |
| [RustRCX](../modules/RustRCX/docs/index.md) | Layered sweep models, finite differences, boundary elements, finite volumes and TICER reduction | Compare the layer stack and coupling thresholds across Magic, KLayout PEX and OpenRCX runs. |

## Circuits and fields

| Tool | Background | What to check |
| --- | --- | --- |
| [RustSchem](../modules/RustSchem/NOTICE) | IEEE 315 symbols and analog drafting conventions from Razavi, Allen and Holberg, Gray and coauthors | Inspect pin order, connectivity and symbol attribution. |
| [RustSpice](../modules/RustSpice/docs/index.md) | SPICE, modified nodal analysis, KLU sparse solves, Gear integration, harmonic balance, periodic steady state and Ozaki-II arithmetic | Record solver, tolerances, device modules and model providers when comparing to ngspice. |
| [RustEMS](../modules/RustEMS/docs/index.md) | Partial equivalent element circuits, RWG basis functions, mixed-potential integral equations, precorrected FFT, AAA approximation, vector fitting, Hamiltonian passivity tests and adjoint sensitivities | Compare like port planes, meshes and reference impedances. Distinguish simulation from measurements. |
| [RustSRAM](../modules/RustSRAM/docs/index.md) | Six- and eight-transistor cells and multiport memory organizations | Match ports, corners and characterization conditions. IHP prebuilt macros supplied the comparison views. |

## Bibliography

[Download the merged BibTeX file](references.bib). The [source register](../facts/sources.json)
preserves each citation key, the originating bibliographies and the role of
each entry. It primarily covers logic, languages, numerical methods and
timing. Other topics above are reading directions. See the
[tool acknowledgements](acknowledgements.md) for executable references
and [provenance](provenance.md) for revision history.
