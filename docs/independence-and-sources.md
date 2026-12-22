# Sources and independence

RustEDA is an open-source research project implemented in Rust.
It is independent of the Rust Project, the Rust Foundation, the foundries
and the other projects named in these pages. We use names descriptively
to identify the language, tools and processes involved. We claim no
affiliation, endorsement or trademark permission. We will review naming
before broader promotion, trademark registration or commercial use.
See the [Rust Foundation trademark policy](https://rustfoundation.org/policy/rust-trademark-policy/).

AI tools assisted with development and documentation.

## How to read a credit

| Role | Meaning and example |
| --- | --- |
| Redistributed | A copy is present in a specific channel. RustSys historical archives contain SERV RTL. The member index records file-level notices and hard links. |
| Consulted | A public interface or document informed the work. Examples include LibreLane 3.0.16 contracts and published IHP process rules. |
| Background | A paper or textbook explains an algorithm or convention. Examples include placement literature and analog schematic conventions. |
| Black-box reference | A separate executable evaluated a design. The comparison depends on its version, configuration and inputs. |
| Not measured | A related project provides context. Mentioning it supplies no performance evidence. |

A tool can play different roles in separate experiments. OpenROAD ran as
an external executable in a local recipe. No result from that recipe
measures OpenROAD-flow-scripts or LibreLane as a distribution.

## Software, designs and processes

We thank the contributors to Yosys, ABC, OpenROAD, OpenSTA, KLayout,
Magic, Netgen, Icarus Verilog and ngspice for the tools used to check
specific outputs. The [comparison guide](comparisons.md) lists which
questions a reference run addresses. Credit also goes to LibreLane for
its documented flow interfaces and to IHP, SkyWater and GlobalFoundries
for open process data.

The [suite notices](../THIRD_PARTY_NOTICES.md) identify evaluation
designs, their authors and terms. See [Studio source access](../apps/THIRD_PARTY_NOTICES.md)
for covered dependencies and the [SERV inventory](../modules/RustSys/THIRD_PARTY_NOTICES.md)
for archive credits. Each module records its own inputs and licenses.
Install process data and reference executables separately. Project
licensing does not extend to independently installed dependencies.
