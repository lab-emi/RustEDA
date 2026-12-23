# RustEDA third-party notices

Project code is covered by the [Apache License 2.0](LICENSES/Apache-2.0.txt).
Retain [NOTICE](NOTICE) and all applicable upstream notices with copies.
Dependencies and external inputs keep their own terms. `LICENSES/`
contains licenses used by files in this checkout. `third-party/` keeps
separate texts for external components, including the [MPL terms](third-party/MPL-2.0/LICENSE)
for Studio dependencies.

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
[PicoRV32 ISC notice](third-party/picorv32/LICENSE).

The [PULPissimo harness](integration/pulpissimo_soc/README.md) uses the
[PULP Platform](https://github.com/pulp-platform/pulpissimo) as an external input.
The local SoC wrapper keeps its [SHL-0.51](LICENSES/SHL-0.51.txt) header.
The [SPDX license list](https://github.com/spdx/license-list-data/blob/8ef412df51e71cd92dafdf837676973375627222/text/SHL-0.51.txt)
supplies the included text. For distribution of this wrapper we select the Apache-2.0 option offered
by that license. This choice covers no upstream Bender dependencies. The
[SRAM testbench](integration/pulpissimo_soc/ihp/sim/tb.v) is a new
Apache-2.0 implementation based on the [adapter interface](integration/pulpissimo_soc/ihp/tc_sram_ihp.v)
and its documented behavior. Supply the IHP models separately.
The original file from `4728ad1` had no separate copyright notice.
Its origin remains unconfirmed. Exclude that historical version from
bundles. Its SHA-256 is
`51201e023b569befbfc62d5373db200e3f18b9f2e50331a41c3af03446fbe77e`.

The [mixed-signal cases](benchmarks/mixed_signal/README.md) contain
Apache-2.0 marked RTL, SPICE, CDL and Verilog-A inputs. Resolve standard
includes, PDK models and OSDI modules from their providers. The case licenses
do not grant rights to those dependencies.

The project's [library catalog](integration/library-catalog.json) records
paths and hashes for locally installed Liberty files. The four historical
plans for the [paired benchmark harness](integration/paired_bench/bench.py)
describe how the project selected inputs, allocated resources and ran
comparisons. The project license covers the catalog and plans. Referenced
libraries, tools and designs retain their own terms.

## RC extraction profiles

The [source register](modules/RustRCX/third-party/profiles.csv) ties the
six profiles in RustRCX and RustROAD to ten data files. The [archive
records](facts/rights.json) identify the corresponding Ciel releases for
[SKY130](https://github.com/fossi-foundation/ciel-releases/releases/tag/sky130-f6eeac7dad085ffcc829ccfd721f7b4ce39edcf7)
and [GF180MCU](https://github.com/fossi-foundation/ciel-releases/releases/tag/gf180mcu-f6eeac7dad085ffcc829ccfd721f7b4ce39edcf7).
Use the listed versions for reproduction. Another technology file can
change the extracted capacitances.

To repeat the check, obtain the four archives listed in `rc_profiles.assets`
under their respective terms. Save them under the listed relative names
in a private directory. With Python 3.13 and `zstd` on the path, run

```sh
python3 scripts/check_rc_profiles.py "$ARCHIVE_DIR"
```

The [checker](scripts/check_rc_profiles.py) verifies the archive and
member digests before running the RustROAD generator in a temporary
directory. It compares all six profiles after accounting for the new
source directory. Keep process inputs out of the distribution until
their redistribution terms have been reviewed.

## Workbench

See [Studio's notice](apps/NOTICE) and [covered source](apps/THIRD_PARTY_NOTICES.md).
A release must include the notices and licenses of the components it ships,
including each engine's own third-party notices. Git submodule links identify
source revisions. They do not deliver a binary's license bundle.

## Prepare a notice review

Use the [collector](scripts/collect_notices.py) in a clean recursive
checkout with the locked crate archives cached locally. For example, on
Apple Silicon run

```sh
python3 scripts/collect_notices.py --target aarch64-apple-darwin
```

The private directory printed by the command contains `index.json`,
project notices under `projects/` and license texts under `texts/` named
by their SHA-256 digests. The index records Cargo normal dependencies and
features for the suite CLI, the same CLI with Studio enabled, AMS and
each engine CLI. The Common libraries appear as dependencies. The index
retains the actual Git dependency revisions even when a workspace pins an
earlier release of another engine. Project notices link to the source tree
at the recorded revision.

For registry crates the collector verifies the archive checksum before
reading license and notice files. [Supplementary records](third-party/cargo/supplements.json)
cover cases without a standalone license file in the Apple Silicon,
Linux x86-64 and Windows MSVC x86-64 graphs. These are dependency
inventories. They make no claim about build or runtime support on those
platforms. The shared MIT terms preserve the permission and warranty text.
They cannot supply a missing copyright notice. Review all flagged cases.

This directory is for review only. The dependency list can include
procedural macros. It omits build and test dependencies, external
installations and files embedded outside Cargo. Before shipping, compare
the actual artifacts and enabled features with this index, verify
generated code and nested assets, attach the applicable texts and
copyright notices, and resolve the [distribution holds](facts/rights.json).
