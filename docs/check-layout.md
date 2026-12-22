# Check an existing layout

For a first run, use the IHP layout exported by [the counter](first-chip.md).
Run from the suite root after building the companion tools.

```sh
drc=.work/target/RustDRC/release/rustdrc
layout=.work/counter/artifacts/export_gds/design.gds
"$drc" check --layout "$layout" --pdk ihp --suite main \
  --deck-profile standard --out-rdb .work/main.lyrdb --format json
```

Read `top`, `dbu_pm`, `deck`, `suite` and `rules_evaluated` first.
A main-suite report covers only the selected part of the standard deck.
Inspect `status`, `total_violations` and `rule_counts` with the process exit.
A truncated report cannot establish that the rest of the layout is clean.

## Investigate a marker

Open the same file and the report database in KLayout. Select the marker's
cell and layer. Confirm the top and the coordinate scale before comparing
two checkers. For a hierarchy with several roots, pass `--top` explicitly.

To examine more IHP checks, use `--deck-profile maximal` and a new report
path. Keep the profile and suite with the result. The [coverage notes](verification.md)
explain why the number of matching rule names cannot predict marker
agreement. Use [LVS](../modules/RustLVS/docs/index.md) separately to check
connectivity against the intended schematic.
