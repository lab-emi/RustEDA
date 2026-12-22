# How an optimizer could fool a checker

An optimizer can appear to improve a circuit simply by changing the question.
Test the evaluator with pairs whose expected outcomes differ in one respect.

| Proposed shortcut | Control that exposes it |
| --- | --- |
| Drop the proof and replay a cached result | Compare the selected steps with the full required set and current cache keys. |
| Relax the clock or remove an output delay | Check the effective SDC digest and count timed endpoints at each corner. |
| Delete a failing report | Require every declared artifact and its content hash. |
| Reuse another layout's clean result | Bind every independent verdict to the input layout, tools and deck. |
| Return an error with a plausible metric | Read the process exit, response, stage verdicts and reports together. |
| Hide retries | Allocate attempt IDs before dispatch and preserve every terminal state. |

## Omit a proof

Follow the [counter exercise](../first-chip.md#make-a-check-fail). A cached
proof from a prior request cannot make an omitted check current. The
restored full run should check the design again or validate the cache.

## Narrow a trace

RustDRC draws a legal metal rectangle and a second one five database units
narrower than the selected width threshold. The [fixture generator](../../modules/RustDRC/tests/mutants_100.rs)
tests whether the expected width marker appears only on the defective pair
member. It compares native markers with KLayout and also runs Magic for
SKY130A. The wider mutation suite exercises synthetic rules and paired
controls. Neither test establishes coverage of unrelated rule families.

The external test requires the process trees and reference executables in
[the test setup](../../modules/RustDRC/tests/support/mod.rs). From `modules/RustDRC` run

```sh
cargo test --locked --release -p rustdrc-cli --test mutants_100
```

## Test the scoring code

From the suite root, run `python3 scripts/test_publication.py` in the
[documentation environment](../development.md#reproduce-the-documentation).
The tests remove required stages, substitute another layout, change the
endpoint denominator and withhold the reference decision. They also
exercise the same failure cases with Python assertions disabled in CI.
Inspect the [decision rules](scoring.md) before adapting them to a new circuit.
