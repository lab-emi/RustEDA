# Contributing to RustEDA

A small reproducer for an incorrect result is valuable. You can also
improve a diagnostic, check a reference measurement or fix a guide. Read
the [code of conduct](CODE_OF_CONDUCT.md) and report [security issues](SECURITY.md)
privately.

## Reproduce the problem

Start from a recursive checkout. Note the suite and engine commits, the
exact command, the process and tool revisions, and the expected and
observed outcomes. Remove personal paths and proprietary designs. Include
a synthetic fixture you can redistribute. For a failed flow, identify
the first failing or skipped step in its receipt.

## Choose a repository

The suite owns orchestration, applications in `apps/`, shared examples
and the unified site. Engine changes belong in their own repositories.
For a cross-repository change, publish and test the engine revision
first. Then update the suite's submodule pointer and name that revision
in the review. The [Common specifications](modules/RustEDA-Common/docs/specs)
define shared boundaries.

Follow the [engineering rules](apps/CONTRIBUTING.md). Use public standards,
documented interfaces and black-box reference runs. Do not copy or
inspect restricted or competing implementations. Record the sources
and licenses of new inputs. Keep integer geometry deterministic. Make
missing evidence visible and test a negative case as well as a passing case.

## Check the change

Use the pinned toolchain. From the suite root run

```sh
python3 ./dev shared
python3 scripts/check_repository_boundaries.py
```

In each changed Rust workspace run

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

Run the affected tests and list any missing dependencies, ignored tests
or skipped checks in the review. For documentation or measurements,
follow the [publication checks](docs/development.md). Keep original
receipts intact and include failures and exclusions when updating a table.

## Submit a change

Keep the diff focused. Describe the user-visible result, the evidence you
checked and any remaining limits. Use Conventional Commits. Read the
[Developer Certificate of Origin](https://developercertificate.org/)
and sign your own commits with `git commit -s` if you can make that
certification. Do not sign on behalf of someone else.
