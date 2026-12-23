# What Changed in Our Numbers

Some earlier summaries treated a completed step as a complete check.
Others compared runs with different work or described an estimate as a
measurement. The original receipts remain in Git. These corrections
explain which conclusions the data support.

## Implementation and timing

The [December comparison](benchmarks/multi-design.md) used a 50 ns clock.
The earlier frequency figure extrapolated from worst slack at that single
constraint. We withdrew the frequency comparison. Establishing an operating
limit requires a clock sweep, rerouting and checking each candidate.
We repeated the flow at [three clock periods](comparisons.md#matched-input-clock-sweep).
Those results still do not establish an operating frequency.

Three of four designs had `flow_ok=true` under the historical policy.
PicoRV32 had a strict `LEC004` result even though its physical checks passed.
The [timing reports](../benchmarks/history/sta-coverage.json) for both
December batches show `drv_status=partial` in all 24 corners. A reported
zero on checked pins leaves pins without applicable limits unresolved.
None of these runs establishes complete electrical coverage.

The reference was our own OpenROAD-based recipe. It omitted post-route
antenna repair, slew and capacitance margins and clock-net repair.
We have withdrawn the general speed comparison. RustEDA used more cell
area and vias on every design. Its routes were longer on three.

## PULPissimo synthesis

We withdrew the SKY130 and IHP full-SoC measurements. The old conversion
removed width casts inside concatenations, shifting AXI request fields.
The [input preparation script](../integration/pulpissimo_soc/prepare.py)
now preserves the casts. The standalone Ibex core comparison remains
unverified against the original RTL. The
[SRAM adapter test](../integration/pulpissimo_soc/ihp/README.md) checks
the memory interface independently. It cannot validate the SoC conversion.

## Automated edits

The earlier interaction-count comparison used a single model and one trial
with unequal prompts and budgets. The companion task took 35 turns, up
from 32 and all ten retained flow receipts had `ok=false`.
We withdrew the efficiency claim. The [preregistered pilot](agents/pilot.md)
reports strict completion and uncertainty for a narrower task.

## Mixed signal and RF

The [mixed-signal case](mixed-signal.md) recorded **3.82% idle** and
**11.11% active** bridge overhead. The stress run took **357.5 ms** for
**5,440,063 events**. The filename of the second RustEMS campaign suggests
December 8. Its payload says December 22, 2026. Campaign v0.2.0 used a
v0.1.0 binary with `source_modified=true` and previously stored Palace
results. Calibration used a held-out simulated corner. No physical VNA
measurement was made in that example.

## What the smaller comparisons measured

| Tool | Correction |
| --- | --- |
| RustDRC | IHP has 148 standard and 668 maximal checks. Literal identifiers cover 666 of 903 audited IDs. A match by name does not prove equivalent semantics. |
| RustLVS | The [SKY130A reports](../modules/RustLVS/benchmarks/sky130-history.json) belong to different GDS files. The original batch matched 89,043 devices and the recheck matched 89,053. The December table uses the recheck. |
| RustSRAM | The single-port set measured 94 of 108 comparisons, leaving 14 unmeasured. The two-port set measured 58 of 60, leaving 2 unmeasured. |
| RustLayout | Six fixtures on two backends gave twelve comparisons. Allowing one pixel of tolerance changes the interpretation. The lowest raw intersection over union was 0.75389. |
| RustSpice | The compact-model comparison included a 0.089% deviation. Agreement within a tolerance does not imply identical floating-point results. |

## Other evidence limits

An exploratory GF180MCU D counter run reported 459 native flags, including 324
`CO.6a` and 135 `V1.3b` findings. GF180MCU D remains a preview.
The historical Yosys/SBY audit contains a traceback in a version field.
That tool identity remains unverified. The
[LibreLane projections](../benchmarks/history/librelane/README.md)
preserve earlier measurements without establishing a current comparison.
