---
archive: true
title: December implementation measurements
---

# December implementation measurements

**Archive.** Read the [corrections](../errata.md) before citing this historical record.

This historical table uses the December 22, 2026 receipt. The host was an
Apple M6 with twelve logical cores. Both flows used a 50 ns constraint.
The times are single observations of different recipes. They include work
after routing. Treat the status as part of each result.

<!-- facts:comparison -->
| Design | RustEDA (s) | Our OpenROAD-based recipe (s) | Cell area | Wire length | Vias | Historical flow result |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| IHP SHA-256 | 8.691 | 241.518 | +10.2% | −7.0% | +15.3% | Passed |
| IHP PicoRV32 | 15.303 | 442.658 | +6.2% | +46.7% | +30.5% | Failed, `LEC004` |
| IHP AES | 18.749 | 526.560 | +3.7% | +6.5% | +9.2% | Passed |
| SKY130A SHA-256 | 12.289 | 259.209 | +13.9% | +8.6% | +79.2% | Passed |
<!-- /facts:comparison -->

Each delta is the RustEDA value divided by the reference value, minus one,
expressed as a percentage. Area excludes fillers. RustEDA used more area and
more vias on all four designs. Only IHP SHA-256 had shorter wires.

## Limits of this comparison

- The reference combined Yosys/ABC, OpenROAD, OpenRCX, OpenSTA and layout
  checks. The recipe omitted post-route antenna repair, clock-net repair
  and slew and capacitance margins. Neither LibreLane nor OpenROAD-flow-scripts
  supplied this recipe.
- Only three historical `flow_ok` values were true. Partial electrical
  coverage at all three corners prevents treating any row as a complete
  result under the current policy.
- These timings do not establish achievable clock frequency or a repeatable
  speed advantage. A fair comparison requires matched work, repetitions,
  a clock sweep and independent checks of both final layouts.

See [the input and artifact digests](../../benchmarks/history/rtl-inputs.json),
[the corner reports](../../benchmarks/history/sta-coverage.json) and
[the corrections](../errata.md).
