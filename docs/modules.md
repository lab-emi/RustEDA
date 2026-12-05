# Architecture

RustEDA is a single clean-room EDA product organized around an integrated application workspace (`apps/`) and eight independently versioned engine/foundation submodules (`modules/`). There is no root Cargo workspace; engines exchange versioned binary workspaces (`.rbin`), standard EDA formats (Verilog, Liberty, SDC, SPEF, LEF/DEF, GDSII, OASIS, AIGER), and structured `rusteda.v1` JSON CLI contracts.

| Component | Responsibility | Location |
| --- | --- | --- |
| **RustEDA CLI** | Unified public entrypoint (`./rusteda`) | `apps/crates/apps/rusteda-cli` |
| **RustEDA Flow** | Native step-graph executor, checkpoints, `--base-rev` locking & recovery | `apps/crates/apps/rusteda-flow` |
| **RustEDA Studio** | Interactive hierarchy, timing cones, RTL cross-probing & shared selections | `apps/crates/apps/rusteda-studio` |
| **[RustSys](modules/rustsys/index.md)** | Bounded RTL synthesis, AIG optimization, Liberty mapping & formal LEC | `modules/RustSys` |
| **[RustSTA](modules/ruststa/index.md)** | Deterministic multi-corner NLDM + SPEF RC static timing analysis | `modules/RustSTA` |
| **[RustROAD](modules/rustroad/index.md)** | Electrostatic placement, CTS, routing, antenna repair & GDSII | `modules/RustROAD` |
| **[RustRCX](modules/rustrcx/index.md)** | Pure-Rust 2.5D/3D RC extraction (`fd3d`, `bem3d`, 2D FVM, TICER, SPEF/SPICE) shared by `RustROAD` & `RustLayout` | `modules/RustRCX` |
| **[RustLayout](modules/rustlayout/index.md)** | Pure-Rust `wgpu` GDSII/OASIS viewer, `.rlay` mmap cache, live GPU XOR diff & interactive `RustRCX` PEX | `modules/RustLayout` |
| **[RustSRAM](modules/rustsram/index.md)** | Clean-room IHP SG13G2 memory compiler: 1P/2P/1R1W SRAMs (drawn transistor-level periphery) & multi-port register files | `modules/RustSRAM` |
| **[RustSpice](modules/rustspice/index.md)** | Differentiable SPICE circuit simulation & discrete adjoint sensitivities | `modules/RustSpice` |
| **[RustEDA Common](modules/rusteda-common/index.md)** | Pinned foundation: arenas, format parsers, mmap workspaces & SoA compute | `modules/RustEDA-Common` |

## Shared Foundation Boundary

`RustEDA-Common` is the sole owner of `rusteda-core`, `rusteda-workspace`, `rusteda-formats`, `rusteda-compute`, and `rusteda-cli-common`. Downstream repositories (`RustSys`, `RustSTA`, `RustSRAM`, and `apps/`) pin one exact `RustEDA-Common` commit revision rather than copying shared code, enforced by `./dev shared`.

[Flow guide](flows.md) · [RustEDA Studio](workbench/index.md) · [Shared foundation workflow](shared-foundation.md) · [Application integration](application-integration.md)

## Latest Verification Milestones (2026-12-05)

- **Differentiable SPICE accuracy, KLU-class solver & Apple Metal Ozaki-II (`RustSpice`)**: Verified **435/435** workspace tests (`0` clippy warnings), **874/951 PASS / 0 FAIL / 0 known gaps** differential accuracy (`720/720` `--teeth` sharp, `0` blunt), **400/400** random fuzz decks + **200/200** hostile mutants (`0` panics), closing all 16 historical static capability gaps (`.if`, `Q`/`J`/`Z`/`B`/`S`/`W`/`T`/`O`, MOS `LEVEL=2/3/4/6`), adding `.ac`/`.noise` (`6.33e-10` / `1.74e-7` vs `ngspice-47`) and live OpenVAF OSDI v0.3/v0.4 (`3.25e-19 A` vs `ngspice-47`), beating `ngspice-47` SPARSE/KLU on **all 69/69** timed performance cases (**1.91×–11.5×**, `0` losses) plus large 10k–13.8k MOS/SRAM arrays (**1.47×–2.49×** vs KLU via `CircuitSparseLu`), and demonstrating live Apple M6 Metal GPU ETH Ozaki-II FP64 DGEMM at **`298.6` GFLOP/s** (`4.89×` vs 1T CPU, `1.51e-15` rel. error). [RustSpice Benchmarks](modules/rustspice/benchmark_report.md) · [Ozaki-II GPU Study](modules/rustspice/ozaki_gpu_acceleration.md)

- **Compiled SRAM & register-file compiler (`RustSRAM`)**: Drawn transistor-level periphery beats IHP SG13G2 prebuilt macros across every measured metric — **94/94** single-port metrics (16 sizes up to `4096×16`) and **58/58** two-port metrics (10 sizes up to `1024×32`) with **zero losses**; compiled register files cut outline area **4.3–32.5%** vs `RustSys` at `≥ 128` bits; 14 reference macros pass all 8 release gates with defect controls; Ibex RTL-to-GDS closes `114/114` steps on `sg13g2_stdcell` with two compiled `1024×32` SRAM macros. [RustSRAM Benchmarks](modules/rustsram/benchmarks.md)

- **Three open PDKs (Ibex + hard SRAM)**: Paired quiet-host 3-block confirmations on **IHP SG13G2** (`7.95×` to GDS, `3.27×` signoff, `9/9 PASS`), **clean single-binary non-PGO SKY130A** (`3.55×` to GDS, `631 MiB` RSS, `0/0` DRC, `0/0/0` TT/SS DRVs, `−35.3%` vectorless power, `3/3` bit-exact GDS), and **GF180MCU D** (`1.50×` with metal fill). [Three-PDK benchmark](benchmarks/ibex-three-pdk.md)
- **Multi-design generalization**: `picorv32_top` (`8.39×`), `aes_core` (`6.62×`), and `sha256_core` (`5.40×`) all pass **8/8 independent signoff gates** on IHP SG13G2 (`3.6–4.8×` less RAM), plus dual-PDK SKY130A `sha256_core` (`1.59×`, `0/0` DRC). [Multi-design report](benchmarks/multi-design.md)
- **Tight-clock Fmax stress**: Leads IHP 25 ns (`45.0–49.5 vs 41.3 MHz`, `9.5×` faster) and SKY130A 40 ns (`31.93 vs 26.06 MHz`, `4.15×` faster) while transparently documenting open gaps on ultra-tight IHP 20 ns and GF180 65 ns clocks. [Tight-clock Fmax](benchmarks/tight-clock-fmax.md)
- **Formal LEC state correspondence**: `RustSys` + `signoff_logic.py` now discover reset-reachable re-encoded FSM state maps with proved valid-code invariants alongside arbitrary-initial one-to-one ABC equivalence.
- **Standalone engine benchmarks & archives**: Full stage-by-stage IHP host campaigns (2026-11-02 / 11-05 / 11-13) and post-campaign RustSTA RSS & RustROAD extraction A/Bs remain preserved in [Engine status](engine-status.md) and [Benchmarks](benchmarks.md).
