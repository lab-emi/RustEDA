# Preparing a RustEDA release

Use one suite revision and its exact module commits for the review. The
documentation can ship independently of source archives, packages and
binaries. A successful build covers only the channels it actually checks.

## Reproduce the candidate

Start from a clean recursive checkout with full history. Use the
[development guide](docs/development.md) to install the locked documentation
tools, build the site and check both renderers. Record `git rev-parse HEAD`,
`git submodule status --recursive`, workflow URLs, failures and explicit
skips. A green check on a different commit cannot cover this revision.
Check the series in each repository against its own starting commit.

```sh
python3 ./dev shared
python3 scripts/check_repository_boundaries.py
python3 scripts/audit_release.py inventory --recursive
python3 scripts/audit_release.py receipts --check
python3 scripts/audit_release.py site --all-targets
```

Keep the original site artifact and its digest for recovery. Only
`.work/docs-site/` is the approved export. See the [trial and rollback
procedure](scripts/zensical/README.md) for the alternative build.

## Observe first use

For a volunteer who has never used the suite, provide a fresh checkout
and the public README. Give the task in plain language. Ask them to build
a counter layout, inspect the result, run the documented negative example
and restore full checking. Do not supply commands, a prepared output
directory or hints. Record interruptions, requests for help and failed
attempts as well as successes. Keep any personal information and raw logs
private. Use the following record only with the participant's consent.

| Record | What to keep |
| --- | --- |
| Starting point | Suite revision, platform, process, installed tools, available process data and whether the output directory was empty |
| Timings | Setup or download time, time from ready tools to finding the first layout and time through recovery. Compare the second interval with the five-minute target. CLI elapsed time alone cannot establish this. |
| Observations | Exit codes, whether the participant found the layout, identified the omitted check and explained one timing exclusion |
| Outcome | Completed unaided, completed with help, stopped or unobserved, plus the first confusing instruction and any missing prerequisite |

As the observer, preserve a copy of `flow-receipt.json` outside the output
directory immediately after the first command that produces a layout and
again after the deliberate omission. Use `.work/cold.json` and
`.work/skipped.json`. Leave the restored output in place. On the machine
that ran the test, inspect a local summary after the session.

```sh
python3 examples/first-chip/walkthrough.py --pdk ihp --cold .work/cold.json --skipped .work/skipped.json --output .work/counter
```

Adjust the output path and process for the participant's run. The checker
verifies the receipts, restored step records, fixture inputs, layout digest
and reported timing scope. It always leaves independent observation unset.
An automated replay or a missing observation cannot establish an unaided
first run. Retain the outcome even if there are no receipts.

## Inspect portable binaries

For a distribution review, build in a private, empty Cargo target directory.
Set `RUSTEDA_PORTABLE_BUILD=1` **at build time**. This omits the compile-time
checkout fallback from RustEDA's companion and RF cache discovery and
RustSchem's model search. Place companions in the documented checkout layout
or configure them explicitly. Use `RUSTEDA_OSDI_DIR` for external models.
RustSpice leaves the build-tree Git fields unknown in this mode. Its legacy
source-tree string is empty. Keep the revision, dirty state and artifact
hash in a separate build record. The benchmark corpus has its own identity.

Remap compiler paths and strip debug information on the **review copy**.
For example, from a clean checkout with the dependencies cached, use an
isolated shell for the headless CLI.

```sh
(
  set -eu
  mkdir -p .work
  CARGO_TARGET_DIR=$(mktemp -d "$PWD/.work/review.XXXXXXXX")
  export CARGO_TARGET_DIR
  export RUSTEDA_PORTABLE_BUILD=1 CARGO_PROFILE_RELEASE_STRIP=debuginfo
  export CARGO_ENCODED_RUSTFLAGS="$(printf '%s\037%s' "--remap-path-prefix=$HOME=/build/deps" "--remap-path-prefix=$PWD=/build/source")"
  (cd apps && cargo build --locked --offline --release --no-default-features --bin rusteda)
  python3 scripts/check_binary_assets.py "$CARGO_TARGET_DIR/release/rusteda"
)
```

The [binary check](scripts/check_binary_assets.py) needs the locked font
crate in the Cargo cache and the RustSpice checkout. It reports each file
in argument order. Path marker indexes start at zero for the current home
and one for the checkout. Supply `--prefix` for each additional build root.
A path or a full match for the held PTX makes the check fail. Exact font
matches help select notices. Keep the full set of applicable notices even
if the linker transformed the data.

Check embedded resources separately. On macOS, a Studio build can retain
source paths inside the compiled Metal library after the executable's
debug symbols are stripped. In an isolated target directory, use
`xcrun metal-dsymutil --remove-source` on the generated `shaders.metallib`
before embedding it. Rebuild, confirm the new library bytes in the CLI,
then test Metal loading and the workbench on the target device. Keep
debug companions private. Inspect the final linked libraries, generated
code, plugins and packed resources separately. A clean literal scan
cannot establish that all paths or third-party assets are absent.

## Review distribution and citation

- Run `python3 scripts/check_distribution.py` from a clean recursive
  checkout with Cargo, cargo-deny and REUSE installed. The private
  directory it prints contains each repository's Git object IDs, modes,
  revisions and results for `cargo metadata`, `cargo tree`, `cargo deny`
  and `reuse lint`. The app tree has an additional REUSE check. Workspaces
  without their own deny policy use the [suite policy](scripts/distribution-deny.toml).
  Resolve each failed check in `index.json` before release. The optional
  `--offline` mode uses cached advisories. Repeat with current data.
  Keep the raw reports local because they can contain machine paths.
- Inspect each member under `checks.package-list.members`. The check runs
  `cargo package --list` offline, including for members that disable
  publishing. It records Cargo's proposed paths, registry settings, PTX
  files and the presence of three exact root filenames. The
  `reuse_findings` list matches proposed paths to the workspace's REUSE
  findings. It cannot cover generated or renamed files. A repository
  notice outside a crate can be absent from that crate's file list.
  Verify the license and notice contents, other filenames and generated
  files in each actual archive. Withhold PTX until its provenance and
  redistribution review is complete.
- Compare each proposed artifact with the [rights register](facts/rights.json)
  and its own file inventory. Collect the [target notices](THIRD_PARTY_NOTICES.md)
  for each selected binary and inspect the actual linked and bundled files.
  Keep unresolved inputs out of the bundle. A target manifest alone does
  not clear redistribution. Review automatically generated source archives
  before publishing a tag.
- Prepare the release description from [verified results](facts/catalog.json).
  Link the [corrections](docs/errata.md), coverage limits and failed runs.
  Check the author, committer, sign-off and release text against the same
  attribution rules used for the series.
- For a citable software release, obtain a version-specific DOI through the
  project's authorized archive. Verify its title, creators, repository,
  version and deposited files. Set the version, release date and DOI in
  [CITATION.cff](CITATION.cff) when available. Validate the citation, refresh
  the reviewed download hash and repeat the checks on the final revision.
  Never substitute a paper identifier or a placeholder for a software DOI.
- Match the annotated tag to that revision. Verify the archive record and
  DOI resolution before announcing the release. Preserve the release notes,
  checksums, module pins and known limitations with the record. No script
  here creates a tag, deposits files or publishes a release.
