---
title: Engine Development & Phase 0–10 Progress
description: Module-by-module development milestones and receipt-backed verification status across all 11 RustEDA submodules through Phase 10.
---

# Engine development

Updated **2026-12-07**. RustEDA’s **eleven** engine and foundation repositories keep independent Git histories pinned by the superproject; flow, CLI, and Studio live in `apps/`.

## Latest milestones (2026-11-15 – 2026-12-07 · Phases 0–10 + 100×+ Campaign)

| Engine | Key Verified Advances | Evidence |
| --- | --- | --- |
| **100×+ Pure-Rust Flow (2026-12-07)** | Fused single-parse `RustDRC` (`--suite-out`), parallel post-GDS signoff DAG, `69×` faster `RustROAD` `batches_plan`, spanning-rect `RectIndex` + parallel Y-strip unions in `RustRCX`, and SKY130 parallel-finger merging in `RustLVS`: all four multi-design cores close in **`8.85–18.76 s` E2E (`102.5×–137.3×` @ M6 12T; `89.7×–115.2×` @ 4T vs. frozen 4-vCPU Linux LibreLane 3.0.17 baselines, `14/14` PASS, `0` Python)**, confirmed live on the same Apple M6 host by KLayout (`36.7×–42.1×`, `0/0`), Magic (`51.2×`, `0/0`), KLayout+Netgen (`12.7×–14.2×`), Magic+Netgen (`Circuits match uniquely.`), OpenSTA (`≤ 0.02%` Fmax, `0/0/0` DRVs), and Yosys 0.71+ABC (`5.46×` & `−0.9%` on `ihp_aes_core`, `4/4` post-PnR CEC). | [Multi-Design 100×+ Campaign](benchmarks/multi-design.md) · [JSON Receipt](benchmarks/multi-design-100x-20261207.json) |
| **Pure-Rust Flow (Phase 10)** | Zero-Python, zero-`sv2v` `rusteda-flow` (`rusteda.design.v1`) wired for `infer_sram`, `macro_place`, and multi-VDD `pdn` (`68/68` tests); live integrated SoC closes **`16/16` PASS** (`21.91 s`, `59.0 MiB` RSS); 15 primary + 6 larger 3-PDK SV-2017 runs (`≤ 601.3 MiB` RSS) with **0 false negatives** across 9 external referees. | [Phase 10 Campaign](benchmarks/phase10-pure-rust-campaign.md) · [JSON Receipt](benchmarks/phase10-pure-rust-campaign.json) |
| **RustSys** | Native SV-2017 zero-`sv2v` (`12/12` parity), `rustsys lint` (`33/33` mutants, `4.88 ms`), pure-Rust SAT/IC3 `rustsys lec` (`24/24` proofs vs ABC, `44/44` mutants), macro-aware `--goal delay` (`131.5 MHz` IHP), and `--infer-sram` (`10×–1,822×` cell reduction). | [RustSys](../modules/RustSys/docs/index.md) · [Multi-design](benchmarks/multi-design.md) |
| **RustSTA** | Pure-Rust VCD/SAIF power (`power.rbin`), Exact CPPR, generated clocks, decoupled PVT×RC matrix, Crosstalk/SI, CCS high-R driver (`< 1 ps` vs OpenSTA 3.2.0; `≤ 0.298 ps` across 20 Phase 10 corners), and zero-clone `Arc<TimingLib>` (`3.04–3.15×` incr. ECO). | [RustSTA](../modules/RustSTA/docs/index.md) · [Tight-clock Fmax](benchmarks/tight-clock-fmax.md) |
| **RustROAD** | Auto `macro-place` (`-2.0%` to `-25.5%` HPWL, `+18–20%` Fmax), multi-VDD `pdn` + `ir-drop`/EM (`5/5` CLI & `10/10` fault mutants), in-memory `resize` (3-PDK SS closure), native SKY130 `close-antenna` (`2→0` Magic), `export-lef`/`metal-fill`/`check-latchup`, and **106k flat (`540.5 MiB`) / 526k hier. (`356.4 MiB`)** scale. | [RustROAD](../modules/RustROAD/docs/index.md) · [Three-PDK Ibex](benchmarks/ibex-three-pdk.md#clean-single-binary-sky130a-comparison-2026-11-20) |
| **RustRCX** | Track-sweepline DEF extraction (`41.2 ms` 53k wires @ 4T, bit-exact), 3D-FD calibration (`≤ 1.43%` cap err), hierarchical GDS extraction (`0.388 s` 30.8k-FET IHP SRAM @ 4T vs `7.61 s` flat & `44.6 s` Magic), `18–229×` stdcells, extended devices & in-process `RustLVS` binding. | [RustRCX Benchmarks](../modules/RustRCX/docs/benchmarks.md) · [RustRCX](../modules/RustRCX/docs/index.md) |
| **RustDRC** | Clean-room hierarchical + Hilbert halo-tiled GDSII/OASIS DRC & process-order antenna: **`108/108`** 3-PDK mutants (`0` FN vs KLayout/Magic), `109–229×` faster antenna, `1M`-shape hierarchy in `20.4 ms / 19 MiB`, `503k`-shape SRAM in `10.72 s / 198 MiB`, bit-exact `1T–8T`. | [RustDRC Benchmarks](../modules/RustDRC/docs/benchmarks.md) · [RustDRC](../modules/RustDRC/docs/index.md) |
| **RustLVS** | Clean-room hierarchical device-level LVS & ERC with in-process `RustRCX` GDS extraction: **`30/30`** Netgen 1.5.330 agreement, **`60/60`** hostile mutants caught, **`4.38×`** faster than Netgen on 12.7k-FET SRAM (`18.6` vs `81.2 ms`), `0` FN across 15 Phase 10 chips, bit-exact `1T–4T`. | [RustLVS Benchmarks](../modules/RustLVS/docs/benchmarks.md) · [RustLVS](../modules/RustLVS/docs/index.md) |
| **RustSim** | Clean-room 4-state Verilog & IEEE 1497 SDF simulator: **`8,257/8,257`** cycles matched per PDK vs `iverilog 13.0`/`vvp` at **`1.58×–2.41×`** speedup, **`14/14`** SDF timing-check mutants caught, `1 fs` exact time, `O(1)` streaming VCD → `RustSTA power`. | [RustSim Benchmarks](../modules/RustSim/docs/benchmarks.md) · [RustSim](../modules/RustSim/docs/index.md) |
| **RustLayout** | Pure-Rust `wgpu` GDSII/OASIS viewer (`120–400+ FPS`, `3.3–12.7×` parse, `0.048 ms` `.rlay`), **exact-DBU XOR** (`20/20` KLayout mutants), `55.1 ms` 4K render, and `rustlayout.overlay.v1` DRC/LVS/IR-drop heatmap compositing. | [RustLayout](../modules/RustLayout/docs/index.md) |
| **RustSRAM** | **3-PDK self-sufficient** memory compiler (IHP SG13G2, SKY130A, GF180MCU D; `0` legacy tool calls, `≤ 0.555%` Liberty error vs `ngspice-47`, `8192×32` mux-8 `0` routing failures / `0/103` DRC), winning **94/94 1P** & **58/58 2P** vs IHP prebuilt macros (`0` losses) and closing `--infer-sram` flows (`15/15–16/16 PASS`). | [RustSRAM Benchmarks](../modules/RustSRAM/docs/benchmarks.md) · [RustSRAM](../modules/RustSRAM/docs/index.md) |
| **RustSpice** | **22/22** live 3-PDK foundry OpenVAF OSDI fixtures (PSP103/BSIM4/BSIM3 `≤ 0.089%` error, **`1.71×–6.05×`** faster vs `ngspice-47`), **874/874** differential accuracy (`0` FAIL), **69/69** perf wins (**1.47–11.5×**, `0` losses), `1×` adjoints, Apple Metal fused Barrett Ozaki-II FP64 (**`672.0 GFLOP/s`**, **1.81×** vs 12T CPU) & Metal DF64 batched DC (**`1.56M corners/s`**, **2.64×** vs 12T CPU). | [Foundry OSDI](../modules/RustSpice/docs/foundry-qualification.md) · [Ozaki-II GPU](../modules/RustSpice/docs/ozaki_gpu_acceleration.md) · [Batched DC](../modules/RustSpice/docs/gpu_batch_report.md) |
| **RustEDA Common** | Single pinned five-crate foundation powering arenas, tri-PDK parsers, mmap workspaces, zero-dependency Apple Metal/CUDA compute kernels, unified 11-tool CLI contract (`--device auto` default with triple-layer safe CPU fallback, `--threads 0`, `--format`). | [Shared workflow](shared-foundation.md) · [Common](../modules/RustEDA-Common/docs/index.md) |

---

## Archived host campaigns (2026-11-02 – 2026-11-13)

The [2026-11-13 host campaign](benchmarks.md#ibex-host-campaign-2026-11-13)
rebuilt Ibex on SG13G2/EZ130 with two real IHP SRAMs on another 4-vCPU cloud
host (Xeon 2.10 GHz, 15.7 GiB RAM, no swap; every LibreLane stage took less time
than on 2026-11-05, with byte-identical DEF and netlists) with the engine
revisions that superproject `820ffc8` pins (RustSys `86187e6`, RustSTA
`d453782`, RustROAD `f90f2dd`, RustSpice `71875bf`, RustEDA-Common `002f8f6`),
every engine built with Rust 1.100.0 and the native step graph run by the Rust
executor `rusteda flow exec`. The native producer completed all 114 steps and its
layout passed every shared gate with a pass/fail verdict (the OpenRCX extraction
gate reports `extracted_not_qualified` on both layouts); LibreLane's layout failed
the timing gate and its equivalence is `unverified`, so no end-to-end ratio is
published. Each flow has one timed sample.

The [2026-11-05 host campaign](benchmarks.md#ibex-host-campaign-2026-11-05)
rebuilt Ibex on SG13G2/EZ130 with two real IHP SRAMs on a 4-vCPU cloud host
(Xeon 2.80 GHz, 15.7 GiB RAM, no swap; slower than the 2026-11-02 host: every
LibreLane stage took longer) with the engine revisions that superproject `397bfa6` pins
(RustSys `86e59d8`, RustSTA `3550739`, RustROAD `1921481`, RustSpice `d4d6a50`,
RustEDA-Common `6668eec`). The native producer completed all 114 steps and its
layout passed every shared gate with a pass/fail verdict (the OpenRCX
extraction gate reports `extracted_not_qualified` on both layouts); LibreLane's
layout failed the timing gate and its equivalence is `unverified`, so no
end-to-end ratio is published. Each flow has one timed sample.

The [2026-11-02 host campaign](benchmarks.md#ibex-host-campaign-2026-11-02)
built Ibex on SG13G2/EZ130 with two real IHP SRAMs on a 4-vCPU cloud host
(Xeon 2.1 GHz in the measurement-time evidence, 15.7 GiB RAM, no swap). The
receipt lists the engine submodule revisions (`engine_commits`, the 2026-11-01
publication's commits) and identifies each executable by SHA-256. The
repository's run16-class native recipe and LibreLane 3.0.17 read the same
prepared inputs, and the same independent gate scripts checked both layouts.
Each flow has one timed sample, under an 8 GiB memory cap (+2 GiB memsw) for
RustEDA, whose cgroup peak reached the cap through page cache, and a 10 GiB cap
for LibreLane.

The EZ130 SG13G2 tech LEF and cell GDS are reconstructed; 5 of the 7
contract-pinned EZ130 files are byte-identical. LibreLane ran nixpkgs OpenROAD
26Q3 and Yosys 0.70 instead of its pinned OpenROAD `dcf36133` and Yosys 0.62,
with its own post-GRT design repair enabled. On 2026-11-02, RustEDA's layout
passed every design gate, but the run was `unqualified` and its
RustSTA/OpenSTA parity gate `failed` at **1.405 ps** against a 1 ps tolerance.
LibreLane `failed` timing on capacitance and fanout checks, and its equivalence
was `unverified`: the checker cannot name-match 433 renamed registers, a checker
limitation rather than evidence of non-equivalence, and its vendor-model
simulation `passed`. Neither flow passed every gate, so no end-to-end ratio was
published. Each section below summarizes its part of each campaign and the
scope of each comparison; the method sections
([2026-11-13](benchmarks.md#host-campaign-method-and-deviations-2026-11-13),
[2026-11-05](benchmarks.md#host-campaign-method-and-deviations-2026-11-05),
[2026-11-02](benchmarks.md#host-campaign-method-and-deviations)) list every
deviation.

The retained R20/R21 native runs completed all 129 steps and all 16 gates in
**472.2 s and 472.6 s** on 16 logical CPUs, with frozen executables and an
explicit early-check schedule. The [benchmark page](benchmarks.md) separates
the host campaigns from the older matched-reference comparison and records each
host and analysis scope.

## RustEDA-Common

The foundation now includes the IHP/SRAM interface work used by the qualified
Ibex flow: Liberty memory buses and pin metadata, explicit driving-cell
constraints, escaped mapped-netlist identifiers, and bounded connectivity
exports. The deterministic CPU RC charge-fitting implementation uses `f64`.

The five shared crates remain independent of engines, Python and GUI packages.
Source manifests record the shared files; downstream repositories pin one exact
Common commit rather than copying implementations.

The [G1 crossing-query CPU/CUDA session](https://github.com/lab-emi/RustEDA-Common/tree/codex/g1-crossing-session-20261101) is a separate development branch. Device
comparisons on captured geometry do not qualify a GPU-enabled RTL-to-GDS flow;
production Road integration and its runtime-image gate remain unchecked.

**2026-11-13 host campaign.** Common `002f8f69f6ad` is compiled into the
RustSys and RustSTA binaries the campaign timed, including the `rusteda`
workspace CLI; its `export_pin_caps` example is one of the native frontend's
declared tools. It has no separate head-to-head.

**2026-11-05 host campaign.** Common `6668eecae9bb` is compiled into the
RustSys and RustSTA binaries the campaign timed, including the `rusteda`
workspace CLI; its `export_pin_caps` example is one of the native frontend's
declared tools. It has no separate head-to-head.

**2026-11-02 host campaign.** Common `06a9cdac2336` is compiled into the
RustSys and RustSTA binaries the campaign timed, including the `rusteda`
workspace CLI built in RustSTA's tree; RustROAD and RustSpice do not depend on
it. Its `export_pin_caps` example is one of the native frontend's declared
tools. It has no separate head-to-head.

[Module source and qualification](../modules/RustEDA-Common/docs/development-status.md) ·
[Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## RustSys

Opaque SRAM interfaces are now preserved through elaboration, mapping and
netlist export. Port widths, bus indices and instance/pin identities are checked;
unsupported or inconsistent interfaces produce diagnostics. The macro's behavior
continues to come from its original vendor model for independent checking.

The retained Ibex campaign uses two real IHP SRAMs and proves both synthesis and
final equivalence against the original RTL. The retained R20/R21 native runs
record 472.2 s and 472.6 s with all 16 gates; those are whole-flow measurements, not
synthesis-only timings. Sky130 HD and GF180 7T/9T remain the baseline library
coverage; one successful IHP design does not qualify other SRAM configurations.

The bounded native equivalence checker and external CEC retain arbitrary initial
state and explicit work limits. A budget exhaustion is not an equivalence proof.

**2026-11-13 host campaign.** On the same synthesis task (three measured runs
each), RustSys `86187e6` took a median 3.07 s in the two-thread workspace
sequence and 2.19 s in direct mode, against 103.91 s for Yosys 0.70 + ABC with
LibreLane's script (33.8× and 47.4× shorter), at 116,264 against 765,624 KiB
worst peak RSS. The flow's synthesis netlist is byte-identical to 2026-11-05's,
so its QoR is unchanged (145,226.592 µm² against 147,866.947 µm², logic depth 36
against 40), and the flow's synthesis equivalence is `proven`.

PULPissimo full-SoC synthesis measurements were withdrawn because the
converter altered AXI request widths. The standalone core observations
remain available with their original inputs and receipts.
[PULPissimo synthesis archive](benchmarks/pulpissimo.md)

**2026-11-05 host campaign.** On the same synthesis task (three measured runs
each), RustSys `86e59d8` took a median 3.81 s in the two-thread workspace
sequence and 3.04 s in direct mode, against 135.04 s for Yosys 0.70 + ABC with
LibreLane's script (35.4× and 44.4× shorter), at 116,200 against 766,036 KiB
worst peak RSS. Its netlist is now 1.79 % smaller in standard-cell area
(145,226.592 µm² against 147,866.947 µm²) and shallower (36 against 40 logic
cells), and the flow's synthesis equivalence is `proven`.

**2026-11-02 host campaign.** Synthesizing the prepared Ibex RTL to an EZ130 TT
plus SRAM Liberty netlist (three measured runs each), RustSys took a median
2.12 s in the flow's two-thread workspace sequence and 1.36 s in single-command
direct mode (all 4 CPUs), against 102.83 s for Yosys 0.70 + ABC running
LibreLane 3.0.17's synthesis script: 48.5× and 75.6× shorter wall time. Its
netlist is 2.2 % larger in standard-cell area (151,095.773 µm² against
147,866.947 µm²) and deeper (55 against 40 logic cells on the deepest path,
excluding buffers). In each flow's shared synthesis-equivalence gate, the
native synthesis netlist is `proven`; LibreLane's is `unverified` because the checker cannot name-match its
renamed registers, a checker limitation rather than evidence of
non-equivalence.

[Module source and qualification](../modules/RustSys/docs/development-status.md) ·
[Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## RustSTA

The source now includes mixed standard-cell/SRAM Liberty conventions, explicit
global early/late timing derates and driving-cell waveforms on extracted and
propagated-clock paths. RC preparation runs independent nodes within each graph
level on a bounded rayon pool, then commits results in topological order. The
memory estimate includes an additional 184 bytes per node for jobs/results.

Recorded qualification for the parallel-RC source: 259 regular tests passed
(17 ignored), 10 real-PDK campaigns passed across Sky130 HD and GF180 7T/9T,
and 332 OpenSTA black-box comparison values retained the previous maxima
(0.036 ps Sky130, 0.049 ps GF180; 1 ps gate). Full/incremental and 1/2/8-thread
replays retained bit-identical timing tables on the recorded extracted designs.
The retained R20/R21 Ibex native runs measured 472.2 s and 472.6 s; their maximum
same-SPEF RustSTA/OpenSTA difference is 0.475 ps.

These are retained identity-bound results, not a new campaign run during the
publication. GPU, Ngspice and scale tests listed as unchecked in that source QA
record remain unchecked for this revision. Generated clocks, CPPR, CCS and
crosstalk remain outside the supported flow scope.

**2026-11-13 host campaign.** On the same netlist, Liberty, SDC and native SPEF
(three measured runs), RustSTA `d453782`'s TT+SS pipeline took a median 4.692 s
at 2 threads and 3.403 s at 4, against 7.349 s and 6.881 s for OpenSTA's two
corner processes. Its worst peak RSS was 152,088 against 176,060 KiB at 2
threads but **197,060 against 176,252 KiB at 4 threads (11.8 % more)**, where it
was below OpenSTA's on 2026-11-05; the cause was not investigated in the campaign. **Since RustSTA
`de210a6`** (a fixed allocator mmap threshold, and free pages returned at the end of every phase) its worst peak
RSS at 4 threads is 154,144 against OpenSTA's 176,308 KiB in same-load runs (12.6 % less;
[after the campaign](benchmarks.md#ruststa-peak-memory-and-rustroad-extraction-2026-11-13)). The parity
gate `passed`: on identical SPEF the eight compared worst slacks differ by at
most 0.270 ps. The native frontend's ECO rounds and planning helpers are now
`rusteda` commands built in RustSTA's tree; in same-load runs the frontend STA
and ECO stage took a median 13.21 s against 18.20 s for LibreLane's two resizer
steps before global routing (0.73×; 1.18× on 2026-11-05).

**2026-11-05 host campaign.** On the same netlist, Liberty, SDC and native SPEF
(three measured runs), RustSTA `3550739`'s TT+SS pipeline took a median 6.825 s
at 2 threads and 5.317 s at 4, against 11.168 s and 10.566 s for OpenSTA's two
corner processes, with 148,164 / 169,188 KiB against 180,320 / 180,528 KiB
worst peak RSS. The parity gate `passed`: on identical SPEF the eight compared
worst slacks differ by at most 0.164 ps. The 2026-11-02 gap was not fixed in
RustSTA: on a fresh OpenRCX SPEF of that layout the same binaries still differ by
1.2838 ps in TT setup worst slack.

**2026-11-02 host campaign.** On the same netlist, Liberty, SDC and native SPEF
at 4 threads (three measured runs), RustSTA's TT+SS pipeline took a median
15.976 s with 502,876 KiB worst-run peak RSS, against 13.497 s and 267,704 KiB
for OpenSTA's two corner processes. The parity gate `failed`: TT setup worst
slack differs from OpenSTA by **1.405 ps** on native SPEF and 1.284 ps on
OpenRCX SPEF, above the 1 ps tolerance; the other six compared values agree
within 0.22 ps.

[Module source and qualification](../modules/RustSTA/docs/development-status.md) ·
[Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## RustROAD

The development source combines bounded extraction indices and query workers,
single-session antenna repair, an opt-in staggered tap lattice, placement-stage
diagnostics and spacing-aware electrostatic density. The density model accounts
for the same cell spacing required by legalization. Optional checkpoint retention
at an evaluation horizon reports the reason explicitly; the default policy stays
strict. Repeated same-path routing near misses receive bounded repair.

In the qualified Ibex layout, standard-cell non-filler area is 204,053.9 µm²,
routed signal wire is 1,190,522 µm and the via count is 168,381. The complete
CPU flow with two real SRAMs records 472.2 s and 472.6 s, with 16/16 gates,
complete foundry main/antenna checks, device LVS and TT/SS timing. The additional
maximal deck contains 272 categories including LU.a; the main deck checks LU.b.
The qualifier requires the early checked GDS to equal the final GDS byte for byte.

The spacing-aware placer and diagnostic settings are opt-in. Dual-PDK physical
smokes cover Sky130 and GF180. OpenC910 physical closure, general macro flows
and GPU-integrated extraction remain unverified. The R20/R21 measurements use a
pinned campaign recipe, not every default CLI configuration.

**2026-11-13 host campaign.** RustROAD `f90f2dd`'s layout has 187,585.2 µm²
standard-cell area, 895,279.2 µm of routed signal wire and 120,585 vias,
against LibreLane's 197,913.7 µm², 969,571.6 µm and 122,194 (different
netlists; no ratio formed). New route topology controls cut the routed DEF from
about 192 thousand wire pieces to 160 thousand for 2,060 more vias, and OpenRCX
now extracts the native layout in LibreLane's time (1.00× in same-load runs,
overlapping ranges; 1.36× on 2026-11-05). Routing took 266.71 s (global and
detailed, 4 threads) against 75.68 s of global routing with antenna repair plus
2,007.72 s of detailed routing; post-route and antenna repair took 4.74 s and
8.93 s. On the same final layout (three measured runs), **RustROAD extraction was
slower than OpenRCX**: 4.664 s at 4 threads against 3.829 s (1.22×, ranges not
overlapping) and 7.951 s at 2 threads against 3.625 s, with about 3.7 times
OpenRCX's CPU time (after the campaign, RustROAD `fe4b286` took 0.83× that time at 4 threads, level
with OpenRCX there and 1.85× slower at 2, with the same SPEF:
[after the campaign](benchmarks.md#ruststa-peak-memory-and-rustroad-extraction-2026-11-13); RustROAD `8d29a61` took
0.71×, level at 4 threads (0.91×, ranges overlap) and 1.64× slower at 2:
[second round](benchmarks.md#rustroad-extraction-second-round-2026-11-14); RustROAD `e623e82` took 0.66×, narrowly
faster at 4 threads (0.85×) and 1.52× slower at 2: [third round](benchmarks.md#rustroad-extraction-third-round-2026-11-14)); GDS export took 0.498 s against 1.375 s for KLayout. In
same-load reruns of the shared gates the native layout took 0.73× LibreLane's
time in foundry DRC, 0.75× in antenna DRC, 0.69× in LVS and 0.76× in the
latch-up gate.

**2026-11-05 host campaign.** RustROAD `1921481`'s layout has 187,585.2 µm²
standard-cell area, 897,357.3 µm of routed signal wire and 118,525 vias,
against LibreLane's 197,913.7 µm², 969,571.6 µm and 122,194 (different
netlists; no ratio formed). Routing took 302.24 s (global and detailed, 4
threads) against 83.34 s of global routing with antenna repair plus 2,486.85 s
of detailed routing; post-route and antenna repair took 7.34 s and 18.99 s. On
the same final layout (three measured runs), RustROAD extraction took 6.260 s at
4 threads against 5.944 s for OpenRCX (overlapping ranges) and 10.121 s at 2
threads against 5.988 s, with about three times OpenRCX's CPU time; GDS export
took 0.831 s against 1.938 s for KLayout. OpenRCX extracts the native DEF
1.36× slower than LibreLane's in same-load
runs (192,328 against 129,901 wire pieces), and the latch-up gate was slower (1.11×) on the
native layout with the checker of that campaign; with the shared checker of 2026-11-12, changed
for both layouts, it takes 0.78× ([latch-up checker change](benchmarks.md#latch-up-checker-change-2026-11-12)).

**2026-11-02 host campaign.** On the same final routed DEF (three measured
runs), RustROAD extraction took a median 158.823 s on its default 2-thread pool
(the recorded `extract` command passes no `--threads`, so the 4-thread setting is
a second 2-thread sample); OpenRCX took 17.649 s at 2 threads (9.0× shorter) and
17.114 s at 4 threads. RustROAD's GDS
export took 3.019 s against 2.286 s for KLayout's LEF/DEF streamout, and the two
GDS files are not byte-equivalent, so that comparison covers time only. The two
single-sample flows route different netlists and placements, so their routing
times are not an identical-task comparison and form no quotient: RustROAD global
and detailed routing took 389.63 s, against 68.98 s of OpenROAD global routing
with antenna repair plus 1,796.83 s of detailed routing in LibreLane. RustEDA
also spent 179.0 s on post-route repair and 409.35 s on antenna repair and
verification, and its run16-class layout (the R20/R21 recipe inputs are not
published) has 1,679,076.6 µm of routed signal wire and 301,099 vias against
LibreLane's 969,571.6 µm and 122,194.

[Module source and qualification](../modules/RustROAD/docs/development-status.md) ·
[Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## RustSpice

The simulator source (`67.7k` LOC across 11 crates + `5.5k` LOC integration tests) provides a production pure-Rust CPU engine (`rustspice-core`, `rustspice-ir`, `rustspice-macros`, `rustspice-backend-cpu`, `rustspice-solver`, `rustspice-cli`) with four-tier adaptive sparse LU (`Cranelift` JIT, KLU-class `CircuitSparseLu`, `FaerSupernodal`, dense/PCG), adaptive LTE transient integration (`BE -> BE -> BDF-2 -> Trapezoidal`) and `O(1)` streaming rawfiles, complex `.ac` and single-pass adjoint `.noise`, strict SPICE parsing (`.if`, `.param`/`.func`, `.include`/`.lib`, `.osdi`, `ResourceLimits`), full built-in device coverage (`R`/`C`/`L`/`K`, `V`/`I`/`E`/`F`/`G`/`H`/`B`, `S`/`W`, `T`/`O`, extended diodes, BJT `Q`, JFET `J`, MESFET `Z`, MOSFET `LEVEL=1/2/3/4/6`), a live **OpenVAF OSDI v0.3/v0.4** Verilog-A dynamic runtime, and `1× LᵀUᵀ` discrete DC adjoints. GPU backends include optional NVIDIA `cuda-oxide` FP64 batched DC (`rustspice-backend-cuda-simt::batch` with rayon `cpu_ref`) and a live **Apple Silicon Metal GPU ETH Ozaki-II** FP64 DGEMM/ZGEMM engine (`rustspice-backend-metal::{ozaki, metal_gpu}`).

**2026-12-05 Apple M6 verification & `ngspice-47` benchmark.** All **435 / 435** workspace tests and `cargo clippy --all-targets -- -D warnings` pass cleanly (`rustc 1.100.0`). Against black-box **`ngspice-47`** (SPARSE 1.3 and KLU):

- **Accuracy & robustness (0 known gaps)**: 951-case `bench-suite --teeth` returns **PASS** (**874 pass, 0 known gaps, 77 info, 0 unverified, 0 fail**; **720/720** mutation-sensitive, **0 blunt**), closing all 16 historical static capability gaps (`.if`, `Q`/`J`/`Z`/`B`/`S`/`W`/`T`/`O`, MOS `LEVEL=2/3/4/6`), `.ac` (BJT amp `6.33e-10` rel. complex error), `.noise` (MOSFET amp `1.74e-7` rel. PSD error), and `perf_med_diode_mesh_op_32x32`. Live `openvaf-r v24.0.2mob` OSDI Verilog-A NMOS matches `ngspice-47` (`pre_osdi`) to **`3.25e-19 A`** in DC sweep (`27.2 µs`) and `0.11%` in transient (`0` rejected steps). Seeded fuzzing returns **400/400 PASS** and **200/200 hostile mutants clean** (`0` panics); **14/15** independent Python physics/oracle scripts pass.
- **Performance (`bench-suite --group performance` 5 reps, large arrays 5 reps & `bench-ngspice` 7 reps)**: Faster end-to-end than the faster of `ngspice-47` SPARSE/KLU on **all 69 / 69 timed performance cases (`0` losses!)** (**1.91×–11.5×** e2e, up to **15.3×** solve-only; **5.62×** faster & **3.5×** less RAM on 100k diodes; **3.24×** vs KLU on `15³` 3D meshes; constant `2.3 MiB` streaming RSS from `10⁴` to `10⁶` steps) and all 6 `bench-ngspice` families (**1.03×–4.69×** e2e; **4.69×** vs `.sens` / **49.2×** vs `.control` FD loop). KLU-class `CircuitSparseLu` closes every historical `faer-nonlinear-slow` cliff: `fam_mos_array_tran_20` jumps from `0.16×` to **`2.05×` e2e (`17.12` vs `35.17 ms`)**, `perf_med_diode_mesh_op_32x32` jumps to **`2.25×` (`8.00` vs `18.00 ms`)**, `fam_mos_array_tran_71` (15k unknowns, 10k MOS) drops from `>90 s` timeout to **`414 ms` (`1.47×` vs KLU)**, `fam_sram6t_tran_32` to **`205 ms` (`1.60×`)**, and `fam_sram6t_tran_48` (11.8k unknowns, 13.8k MOS) from `166 s` / `605 MiB` to **`469 ms` (`2.49×` e2e, `2.51×` solve-only, `83.4` vs `96.3 MiB` RSS — 354× faster & 7.3× less RAM)**!
- **Apple M6 Metal GPU Ozaki-II (`bench-ozaki --reps 5`)**: Emulates full 53-bit FP64 DGEMM on Apple's zero-FP64 GPU (`MPS` FP16→FP32 + GPU `U192→FP64` CRT) to **`4.88e-16`–`1.51e-15`** error, reaching **`298.6` GFLOP/s** (`4.89×` vs 1T CPU, `0.81×` vs 12T CPU) at $n = 4096$ and **`151.9` GFLOP/s** on Complex 3M ZGEMM ($n = 1024$); power-of-two Ruiz equilibration eliminates $10^8$ SPICE intra-row skew (`6.07e-16`, `0` extra GEMMs).
- **Remaining boundaries**: Built-in BSIM3/BSIM4/PSP103 (`LEVEL=8/14/49/54`) and `.tf`/`.pz`/`.disto`/`.sens`/`.step` remain refused loudly (Verilog-A BSIM4/PSP103 can now be loaded via `.osdi`, pending full Ibex PDK qualification); `b4_cmos_100` runs `1.03×` e2e / `0.78×` like-for-like analysis (at `5.2×` tighter error).

RustSpice is not timed in Ibex RTL-to-GDS and has no transistor-level Ibex result yet. [Full 2026-12-05 benchmark & accuracy report](../modules/RustSpice/docs/benchmark_report.md) · [ETH Ozaki-II GPU study](../modules/RustSpice/docs/ozaki_gpu_acceleration.md) · [Crate audit](../modules/RustSpice/docs/development-status.md)

**2026-11-13 host campaign.** On the RC decks of the new route (eight single
nets of 173–237 unknowns, decks of 10 and 40 nets with 1,836 and 5,614 unknowns)
all 10 cases `passed` the accuracy check, closer to the reference than
default-tolerance ngspice in all 10 on the nominal grid but in only 6 of 10 at
each simulator's own output points; RustSpice `71875bf`'s median per-deck time
was 4.14–7.02× shorter than the faster ngspice solver, at lower peak RSS in
every case (21,664 against 31,216 KiB on the 40-net deck).

**2026-11-05 host campaign.** On the RC decks of the new layout (eight single
nets of 198–291 unknowns, decks of 10 and 40 nets with 2,262 and 6,865 unknowns)
all 10 cases `passed` the accuracy check; RustSpice `d4d6a50`'s median
end-to-end time was 4.32–5.96× shorter than the faster ngspice solver, at lower
peak RSS in every case (24,552 against 34,968 KiB on the 40-net deck).

**2026-11-02 host campaign.** IHP's PSP103 transistor models are not supported,
so RustSpice was compared with ngspice-45 on linear RC decks built from the
native SPEF of the final Ibex layout: eight single nets (548–649 unknowns) and
decks of 10 and 40 nets (5,843 and 20,023 unknowns). All 10 cases `passed` the
accuracy check, and RustSpice's median end-to-end time was 3.68–5.78× shorter
than the faster ngspice solver (seven repetitions per case), at higher peak RSS
(144,152 KiB against 71,608 KiB on the 40-net deck).

[Module source and qualification](../modules/RustSpice/docs/development-status.md) ·
[Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## Flow, CLI and workbench

The integrated application retains revision-guarded disk workspaces, bounded
foreground processes, checkpoints, recovery and shared revision-bound selections.
The IHP producer supports bounded parallel diagnostic commands and explicit stdout
artifact accounting. Foundry-first decisions, whole-input extraction reuse, tap
coverage and maximal-deck results bind the actual producer receipts and immutable
layout. Early-check schedules require byte-identical final GDS; a repair requires
a new serial run. The general recipe composer retains its conservative serial
selection; the latest optimized schedule is recorded as a campaign recipe.

**2026-11-13 host campaign.** Still `unqualified`, the native producer, now
driven by the Rust executor `rusteda flow exec` instead of `producer.py`,
completed all 114 manifest steps in 717.301 s, including its own foundry main DRC
beside the antenna DRC and LVS on two two-CPU lanes, which the receipt verified
to be the identical checks of the shared gates. No frontend step runs Python any
more; six backend steps still run Python wrappers, five around external referee
tools and one for the SRAM macro contract. End to end, in one sample each,
RustEDA measured 751.54 s (sv2v preparation + producer + the latch-up,
simulation, equivalence and density gates) and LibreLane 3,675.96 s
(preparation + flow through `Checker.XOR` + all nine shared gates). LibreLane
fails the timing gate, so the receipt keeps its ratio fields null; divided, the
times give 4.4× with LibreLane's foundry checks on the producer's two-lane
schedule (751.54 s against 3,283.05 s) and 3.5× with every check run one after
another (1,052.46 s against 3,675.96 s).

**2026-11-05 host campaign.** Still `unqualified` (composed without the
unpublished component-qualification evidence), the native producer completed all
114 manifest steps in 888.896 s, including its own foundry main DRC beside the
antenna DRC and LVS on two two-CPU lanes, which the receipt verified to be the
identical checks of the shared gates. End to end, in one sample each, RustEDA
measured 974.19 s (sv2v preparation + producer + the latch-up, simulation,
equivalence and density gates) and LibreLane 4,616.30 s (preparation + flow
through `Checker.XOR` + all nine shared gates). LibreLane fails the timing gate,
so the receipt keeps its ratio fields null; divided, the two times give 4.2×
(3.4× with both flows' foundry checks run one after another). The frontend STA and ECO stage takes
1.18× the time of LibreLane's two resizer steps before global routing in
same-load runs (0.49× all four).

**2026-11-02 host campaign.** Composed without the unpublished
component-qualification evidence, so `unqualified`, the native producer
completed 114 of 119 manifest steps in 1,329.616 s and stopped at its first
failed gate, RustSTA/OpenSTA parity; the remaining gates ran separately with
the same recipe scripts. End to end, in one sample each, RustEDA measured
2,609.93 s (sv2v preparation + producer, including its own native and OpenRCX
extraction and RustSTA/OpenSTA signoff timing, + the DRC, antenna, LVS,
simulation, equivalence and density gates it did not reach) and LibreLane
3,286.87 s (sv2v preparation + flow through `Checker.XOR` + all eight shared
gates). The receipt derives no ratio from them, because neither flow passed
every gate.

[Flow operation](flows.md) · [Workbench](workbench/index.md) ·
[Qualification boundaries](verification.md) · [Host campaign 2026-11-13](benchmarks.md#ibex-host-campaign-2026-11-13) · [2026-11-05](benchmarks.md#ibex-host-campaign-2026-11-05) · [2026-11-02](benchmarks.md#ibex-host-campaign-2026-11-02)

## Experimental source branches

The following snapshots preserve additional development without selecting them in
the production flow. Their READMEs identify their scope and incomplete checks.

| Repository | Branch | Boundary |
| --- | --- | --- |
| RustEDA Common | [G1 CPU/CUDA session](https://github.com/lab-emi/RustEDA-Common/tree/codex/g1-crossing-session-20261101) | Component geometry comparisons; worker/runtime-image and Road integration incomplete |
| RustROAD | [G1 stream capture](https://github.com/lab-emi/RustROAD/tree/codex/g1-stream-capture-20261101) | Original experimental engine base; no whole-flow GPU result |
| RustROAD | [G1 legacy bridge](https://github.com/lab-emi/RustROAD/tree/codex/g1-legacy-bridge-20261101) | Independent bridge prototype; production integration unchecked |

The earlier [G1 CPU session snapshot](https://github.com/lab-emi/RustEDA-Common/tree/codex/g1-cpu-session-20261101) is retained independently of the later CUDA refactor. Its publication does not transfer old ELF qualification to the composite checkout.
