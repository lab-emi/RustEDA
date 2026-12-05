# RustEDA flow engine

Internal implementation of `rusteda flow`, built with the RustEDA applications.
See the [root flow guide](../../../../docs/flows.md), the
[worker contract](../../../docs/flow/rusteda-worker.md) and the
[native step-graph executor](../../../docs/flow/native-executor.md) (`rusteda flow exec`).

The existing `rustlane.*` schema strings are retained solely for disk/receipt
compatibility. This crate does not publish a separate product or binary.

## Optional layout steps

Pin an executable as `tools.rustlayout` in the native manifest. Use
`LayoutRenderSpec` and `LayoutXorSpec` to build command steps and their
`stdout_artifacts` entries. Inputs may be pinned files (`{files:<handle>}`)
or layouts produced by an earlier step (`{output}/<path>`). PNG destinations
are relative to the run output. Add them to the manifest's `artifacts` map
to include their file identities in the run summary.

`rusteda flow exec --dry-run` shows the resolved command and receipt location.
Execution preserves the original JSON in `logs/<step>.stdout` and records its
verified fields in `step-receipts.json`. A malformed receipt or a reported
exact-DBU difference fails the step. A native workspace's custom
`tools.rustlayout` config value must resolve to the manifest's pinned
executable when the manifest includes that pin.
