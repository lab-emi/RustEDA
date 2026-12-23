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
timing. See the
[tool acknowledgements](acknowledgements.md) for executable references
and [provenance](provenance.md) for revision history.

## Further reading

These articles and standards complement the merged bibliography. We list
them as background to the engineering problems. A citation alone establishes
neither implementation fidelity nor measured agreement with the authors.

<!-- facts:reading -->
| Tool | Background reading |
| --- | --- |
| RustSim | [IEEE 1497 and Standard Delay Format](https://standards.ieee.org/ieee/1497/2235/) |
| RustSTA | [IEEE 1481 and library interchange](https://standards.ieee.org/ieee/1481/3339/) |
| RustSTA | [UI-Timer and common-path pessimism removal](https://doi.org/10.1109/TCAD.2016.2524566) |
| RustROAD | [Lu et al. on electrostatic placement with ePlace](https://cseweb.ucsd.edu/~jlu/papers/eplace-todaes14/paper.pdf) |
| RustROAD | [Cheng et al. on RePlAce and routability](https://doi.org/10.1109/TCAD.2018.2859220) |
| RustROAD | [Spindler et al. on legalization with Abacus](https://dblp.org/rec/conf/ispd/SpindlerSJ08.html) |
| RustROAD | [Boese and Kahng on zero-skew clock trees](https://doi.org/10.1109/ASIC.1992.270316) |
| RustROAD | [Hart et al. on heuristic shortest-path search](https://doi.org/10.1109/TSSC.1968.300136) |
| RustLayout | [Kamel and Faloutsos on Hilbert ordering in spatial indexes](https://dblp.org/rec/conf/vldb/KamelF94.html) |
| RustDRC | [He et al. on parallel design rule checking with X-Check](https://www.cse.cuhk.edu.hk/~byu/papers/C149-ICCAD2022-GPU-DRC.pdf) |
| RustLVS | [Kiefer and Neuen on Weisfeiler–Leman refinement and graph structure](https://arxiv.org/abs/1908.05268) |
| RustRCX | [Sheehan on realizable RC network reduction with TICER](https://doi.org/10.1109/ICCAD.1999.810649) |
| RustSchem | [IEEE 315 and circuit drawing conventions](https://standards.ieee.org/ieee/315/515/) |
| RustSpice | [Nagel on circuit simulation with SPICE2](https://www2.eecs.berkeley.edu/Pubs/TechRpts/1975/9602.html) |
| RustSpice | [Davis and Palamadai Natarajan on sparse direct solves with KLU](https://dblp.org/rec/journals/toms/DavisN10.html) |
| RustSpice | [Ozaki Scheme II for matrix products](https://arxiv.org/abs/2504.08009) |
| RustEMS | [Ruehli on equivalent circuits for multiconductor systems](https://doi.org/10.1109/TMTT.1974.1128204) |
| RustEMS | [Rao, Wilton and Glisson on scattering from arbitrary surfaces](https://doi.org/10.1109/TAP.1982.1142818) |
| RustEMS | [Nakatsukasa et al. on adaptive rational approximation with AAA](https://arxiv.org/abs/1612.00337) |
| RustEMS | [Gustavsen and Semlyen on vector fitting](https://doi.org/10.1109/61.772353) |
| RustSRAM | [Seevinck et al. on static noise margin](https://doi.org/10.1109/JSSC.1987.1052809) |
| RustSRAM | [Verma and Chandrakasan on eight-transistor SRAM](https://doi.org/10.1109/JSSC.2007.908005) |
| RustSRAM | [Dual-port write assist under simultaneous access](https://scholars.nthu.edu.tw/esploro/outputs/journalArticle/A-45-nm-dual-port-SRAM-utilizing-write-assist/9957773602406774) |
<!-- /facts:reading -->
