# Run a digital design

## Check the CLI without a PDK

Use a recursive checkout and the repository's Rust toolchain. From the
suite root, build the CLI and inspect the declarative input format.

```sh
(cd apps && CARGO_TARGET_DIR="$PWD/../.work/target/RustEDA" cargo build --locked --release --no-default-features --bin rusteda)
cli=.work/target/RustEDA/release/rusteda
"$cli" flow schema
"$cli" flow steps
"$cli" flow init-config --help
```

`init-config` creates a starting configuration. Provide your own RTL,
top module, clock, constraints and [installed library](pdks.md). Check that
every path resolves relative to the configuration. Choose a clock period
for the design and review the electrical limits.

```sh
"$cli" flow init-config --name counter --rtl examples/first-chip/counter.sv \
  --clock-port clk --clock-period-ns 10 --resize --lint --lec
```

The command prints the starter configuration. `--resize` enables gate
sizing and buffering for this design. Omitting it leaves repair off, as
does loading an older design without a `resize` field. Lint and equivalence
checking have their own flags. Use the [first chip](first-chip.md) fixture
for the complete physical run with its constraints.

## Plan, execute and inspect

Build the [companion engines](modules.md) before execution. Given a
`rusteda.design.v1` file named `design.json`, use a separate output
directory for each design.

```sh
cli=.work/target/RustEDA/release/rusteda
"$cli" flow design-plan --config design.json -w .work/my-run
"$cli" flow run --config design.json -w .work/my-run
"$cli" flow status --output .work/my-run
```

The native executable needs no Python during flow execution. The
`./rusteda` launcher, `./dev` and docs builds use Python. Run the compiled
binary directly in an environment without Python.

![Flow stages from RTL import to layout screening](assets/rusteda-rtl2gds-flow.svg)

Review `flow-receipt.json` and the per-step reports. The run command can
fail even if it produced GDS. A status query reads the existing result.
Its exit code describes the query. Verify the run and its
[required checks](verification.md) before comparing any metrics.

## Editing a revisioned workspace

The revisioned commands have a separate contract. Read the current
revision, then pass that revision as `--base-rev` on mutations that
support it. If another writer committed first, reload and re-evaluate
your edit. A stale revision must never authorize an overwrite.

Some workspace operations, including `flow doctor`, still report
`rustlane.v1`. Dispatch on the actual schema and command. Keep those
responses separate from `rusteda.v1` design receipts until the migration
is complete.
