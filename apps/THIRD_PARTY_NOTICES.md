# RustEDA Studio dependencies

This notice covers the workbench. The [suite notice](../THIRD_PARTY_NOTICES.md)
and individual engine notices identify the other inputs.

## How to get the covered source

Studio uses `option-ext` through the font and directory lookup dependencies.
For the versions in [Cargo.lock](Cargo.lock), download the linked source archive,
check the SHA-256 below and extract it with `tar -xf`. The packages use the
[Mozilla Public License 2.0](third-party/MPL-2.0/LICENSE).

| Component | Where it is used | Source archive SHA-256 |
| --- | --- | --- |
| [option-ext 0.2.0](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate) | Studio dependency through dirs-sys | `04744f49eae99ab78e0d5c0b603ab218f515ea8cfe5a456d7629ad883a3b6e7d` |
| [dwrote 0.11.5](https://static.crates.io/crates/dwrote/dwrote-0.11.5.crate) | Windows text rendering path | `9e1b35532432acc8b19ceed096e35dfa088d3ea037fe4f3c085f1f97f33b4d02` |
| [cbindgen 0.28.0](https://static.crates.io/crates/cbindgen/cbindgen-0.28.0.crate) | macOS build tool | `eadd868a2ce9ca38de7eeafdcec9c7065ef89b42b32f0839278d55f35c54d1ff` |

For example, from a directory containing the first archive, run

```sh
shasum -a 256 option-ext-0.2.0.crate
tar -xf option-ext-0.2.0.crate
```

In the locked normal dependency graph, `option-ext` appears with Studio
on Apple Silicon and Linux x86-64. The all-platform graph also lists
`dwrote` via `zed-font-kit`. Neither appeared in the Windows MSVC x86-64
normal graph for this configuration. Recheck the target before shipping.

Keep these instructions, the license and upstream notices with Studio.
Provide the corresponding covered source for each shipped version, including
any local changes. The links above cover unmodified registry sources only.

## Packaging

Check the target and feature graph of the binary being distributed with
`cargo tree --locked -p rusteda-studio --edges normal`. Use the same target
and features as the build. Include the applicable dependency license texts
and copyright notices. Review build, test and fuzz artifacts separately.
For instance, libfuzzer-sys 0.4.13 includes [NCSA terms](https://spdx.org/licenses/NCSA.html).
A lockfile entry alone does not establish that a component ships in Studio.
