# RustEDA third-party notices

Project code is covered by the [Apache License 2.0](LICENSES/Apache-2.0.txt).
Retain [NOTICE](NOTICE) and all applicable upstream notices with copies.
Dependencies and external inputs keep their own terms.

## Documentation

The [site notices](docs/site-notices.txt) accompany the exported documentation.
They cover Material for MkDocs, the bundled search and interface components,
and icons supplied with the theme. Keep these notices, the theme source maps
and the project license with a copy of the site.

## Evaluation designs

The December implementation campaigns used [secworks AES](https://github.com/secworks/aes/tree/422caf0c7099b00fff748d903e5494812d4a1dde),
[secworks SHA-256](https://github.com/secworks/sha256/tree/9242d918e0660fb8d782144bca0012424b1295dc)
and [PicoRV32](https://github.com/YosysHQ/picorv32/tree/ef203c2b0a3fb793280f5114941416c425c5b461).
The [input index](benchmarks/history/rtl-inputs.json) identifies the RTL by digest,
including the separately prepared PicoRV32 wrapper. The evaluation checkouts
are external. See the [AES](third-party/secworks/aes/LICENSE) and
[SHA-256](third-party/secworks/sha256/LICENSE) BSD terms and the
[PicoRV32 ISC notice](LICENSES/ISC.txt).

The [PULPissimo harness](integration/pulpissimo_soc/README.md) uses the
[PULP Platform](https://github.com/pulp-platform/pulpissimo) as an external input.
The local SoC wrapper keeps its [SHL-0.51](https://spdx.org/licenses/SHL-0.51.html)
header. For distribution of this wrapper we select the Apache-2.0 option offered
by that license. This choice covers no upstream Bender dependencies. The IHP
testbench entered this repository in commit `4728ad1` with no separate
copyright notice. Hold it out of release bundles pending confirmation of origin.

The [mixed-signal cases](benchmarks/mixed_signal/README.md) contain
Apache-2.0 marked RTL, SPICE, CDL and Verilog-A inputs. Resolve standard
includes, PDK models and OSDI modules from their providers. The case licenses
do not grant rights to those dependencies.

## Workbench

See [Studio's notice](apps/NOTICE) and [covered source](apps/THIRD_PARTY_NOTICES.md).
A release must include the notices and licenses of the components it ships,
including each engine's own third-party notices. Git submodule links identify
source revisions. They do not deliver a binary's license bundle.
