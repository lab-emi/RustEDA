# Development

Read the [contribution guide](../CONTRIBUTING.md) and
[code of conduct](../CODE_OF_CONDUCT.md). Report potential security
issues [privately](security.md). The [release checklist](../RELEASING.md)
covers the independent walkthrough, distribution review and software citation.

Start with Git, Python 3.11 or newer and the Rust toolchain pinned in
`rust-toolchain.toml`. The suite workspace lives in `apps/`. Its dependency on
RustEDA-Common is pinned to the same revision as the submodule.

```sh
git clone --recurse-submodules https://github.com/lab-emi/RustEDA.git
cd RustEDA
./dev status --json
./dev doctor
./dev shared
./dev test RustEDA --no-default-features
python3 scripts/check_repository_boundaries.py
```

## Reproduce the documentation

Use Python 3.13 for the documentation environment. Run the following in a
recursive checkout with the full Git history available for historical data.

```sh
python3.13 -m venv .work/docs-env
. .work/docs-env/bin/activate
python -m pip install --require-hashes -r docs/requirements.txt
python scripts/project_historical_baselines.py --check
python scripts/publish_facts.py --check
python scripts/test_publication.py
python -O scripts/test_publication.py
python scripts/build_docs.py
python scripts/check_publication.py
python -m http.server 8000 --directory .work/docs-site
```

## Review a result or page

1. Keep the original result immutable. Record its hash, scope, command,
   hardware, timing boundary and any missing provenance in `facts/catalog.json`.
   Use `null` for unavailable fields. Audit the measurement and its limits
   before adding a formula or changing a denominator in `facts/claims.json`.
2. Check input rights and notices against `facts/rights.json`. Record the role
   of each reference or tool in `facts/sources.json`. Review redistributable
   content separately for each channel.
3. Run `python scripts/publish_facts.py` and inspect the diff, including the
   disadvantages and failed runs. Generated regions have paired `facts` comments.
   Commit module changes first, then update their Git links in the suite.
4. Review the intended destination and content before recording each SHA-256
   in `facts/publication.json`. Use `shasum -a 256 FILE` or `sha256sum FILE`.
   Exclude working notes explicitly. New files and changed inputs fail the
   build until classified. For a retired page, add a source link with a
   unique `note-` ID to the [archive](archive.md). Map the old HTML path
   to that fragment in `redirects`. Point copies of a shared specification
   to its RustEDA Common entry. Review changes to the retired URL list
   against the previous export before updating its test fingerprint.
5. Repeat the checks above. The publication check builds a second copy and
   compares the HTML and search index. Inspect the site at narrow widths,
   in both color schemes and with reduced motion enabled.

## Check the rendered site

With Chrome, Node.js and npm installed, build the documentation, then run

```sh
npm ci --prefix scripts/site-tests --ignore-scripts --no-audit --no-fund
npm test --prefix scripts/site-tests -- --full --capture
```

The test serves the export on loopback. It checks narrow and wide
layouts, reduced motion, keyboard focus, light and dark colors, chart
label sizes and the effective viewport at double zoom. It runs axe on
the rendered pages and saves a report and optional screenshots under
`.work/site-checks/`. The full run follows every retired URL at a width
of 390 CSS pixels and checks that the target link is visible and highlighted.
Omit `--full` for a shorter sample. Inspect the
screenshots and use the site with a keyboard. Automated tests cover
only some accessibility requirements.

## Review the renderer migration

The [Zensical trial](../scripts/zensical/README.md) runs alongside the
Material build. It compares the unified site and four module sites in
separate directories. Only the Material job can supply the Pages artifact.
The trial guide lists the checks to repeat before switching or rolling back.
