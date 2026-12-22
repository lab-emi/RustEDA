# Engine limits

Find an engine in the [module index](modules.md). Use its help output and
supported input subset when preparing a design.

| Module | What to check |
| --- | --- |
| RustEDA-Common | Pin the common revision and verify the shared specifications. |
| RustSys | Check proof scope and timeouts. Native equivalence uses SAT, FRAIG sweeping and induction. ABC supplies external PDR checks. |
| RustSim | Inspect unsupported constructs and validate the timing models against a separate simulator. |
| RustROAD | Inspect congestion and unconnected nets. Review antenna and timing after routing. |
| RustSTA | Check constrained endpoints and the coverage of transition, capacitance and fanout limits at each corner. |
| RustRCX | Check the process stack and compare representative nets with a field solver. |
| RustDRC | Record the selected rule profile. Native checks cover a subset of the process rules. |
| RustLVS | Inspect device normalization, graph refinement and backtracking results before accepting a match. |
| RustLayout | Check mask geometry separately from image rendering. Rendering tests allow a one-pixel tolerance. |
| RustSchem | Check symbol pin mapping and device models before simulation. |
| RustSpice | Report the numerical tolerance, solver, models and stimulus for each comparison. |
| RustEMS | Record the solver and stack. The calibration example uses a simulated process corner. |
| RustSRAM | Check the exact port configuration, bitcell, corners and reference coverage for each view. |

Review [coverage](verification.md) and [the historical corrections](errata.md)
before citing a result.
