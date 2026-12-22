# Acknowledgements

Every example here depends on other people's work. Designers shared RTL,
foundries and collaborators published process data, and maintainers built
tools that let us check our answers.

## Design authors

Thanks to secworks for the AES and SHA-256 cores, Clifford Wolf and
contributors for PicoRV32, Olof Kindgren and contributors for SERV, and
the PULP Platform for PULPissimo. See the [design index](../benchmarks/history/rtl-inputs.json)
for evaluation inputs and the [suite notices](../THIRD_PARTY_NOTICES.md)
for revisions and licensing.

The [RustSys inventory](../modules/RustSys/THIRD_PARTY_NOTICES.md)
also covers Ibex, VexRiscv, OpenC910 and other workloads. RustDRC records
the [IHP layout sources](../modules/RustDRC/benchmarks/ihp_tapeouts.json).
A reference to a layout does not grant permission to republish it.

## Data, interfaces and tools

The role in each row applies to the use described. An executable reference
runs separately on a particular input. An interface credit alone provides
no comparison result.

<!-- facts:credits -->
| Project or author | Role | Scope |
| --- | --- | --- |
| SERV | redistributed | RustSys historical RTL archives with member-level terms |
| epaint_default_fonts | redistributed | GUI dependencies for RustLayout, RustROAD and RustSchem |
| option-ext | redistributed | Studio dependency |
| LibreLane | consulted | Public interface contracts at 3.0.16 |
| IHP Open PDK | consulted | Published SG13G2 process data |
| SkyWater | consulted | SKY130 process data |
| GlobalFoundries | consulted | GF180MCU process data |
| OpenROAD | black-box reference | Physical implementation in the local recipe |
| ABC | black-box reference | External logic checking and PDR |
| Yosys | black-box reference | Logic synthesis |
| KLayout | black-box reference | Geometry, rule and device checks |
| OpenSTA | black-box reference | Timing |
| Magic | black-box reference | Layout checks and extraction |
| Netgen | black-box reference | Device comparison |
| ngspice | black-box reference | Circuit simulation |
| Icarus Verilog | black-box reference | Digital simulation |
| AWS Palace | black-box reference | Stored solver results |
| OpenROAD-flow-scripts | not measured | Related integration project |
| OpenRAM | not measured | Context for the IHP prebuilt macro comparison |
| analog-canvas | background | Connectivity-aware editing inspiration |
| Behzad Razavi | background | Analog drawing conventions |
| [Deng et al.](https://arxiv.org/abs/2607.17528) | background | How tool interfaces affect completion of RTL-to-GDS tasks |
| [DAC session on AI-assisted debugging](https://dac.com/2026/towards-a-fully-ai-native-eda-stack) | background | Design context and waveform access for verification agents |
<!-- /facts:credits -->

We also thank Qucs-S, xschem and KiCad for schematic and board workflows,
OpenVAF, OSDI and compact-model authors for simulator interfaces and models,
and the maintainers of the Rust compiler and crates used throughout the suite.
The [schematic notice](../modules/RustSchem/NOTICE) credits the authors and
illustration conventions behind the drawings.

[Knowledge lineage](lineage.md) · [Licenses and notices](licenses.md) ·
[How we classify sources](independence-and-sources.md)
