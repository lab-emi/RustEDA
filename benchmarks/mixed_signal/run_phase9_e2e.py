#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Phase 9 End-to-End Mixed-Signal Qualification Suite (North-Star Goals G1–G8).

Runs real compiled LLVM `--release` RustEDA binaries across:
  - G1: RustSchem v2 RTL/VA import, OSDI warm cache, ERC & partitioner
  - G2: 3-PDK (IHP SG13G2, SKY130A, GF180MCU D) 8-bit sar_adc_top Tier 0->1 virtual P&R
  - G3: rusteda-ams lock-step co-sim (Bench A 10 fs/1 ps + 10x det, Bench B functional/transistor/
        routed-gate-SDF+PSP103 256-code midpoint recovery, Bench C LDO, Bench D Bidir)
  - G4: Stacked Mixed Plot SVG/PDF/PNG export (when RustSchem Phase 4B binary is staged)
  - G5/G6/G7/G8: RustLayout custom layout / DRC / LVS / strict-port PEX / Tier 0->3 zero-config
        promotion / 0 P&R re-run body swap / 3-tool semantic focus latency

Emits a single portable `rusteda.v1` JSON receipt with exact submodule SHAs and zero local paths.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).resolve().parents[2]
BENCH_DIR = pathlib.Path(__file__).resolve().parent

sys.path.insert(0, str(BENCH_DIR))
import run_mixed_signal_campaign as camp  # noqa: E402
import spef_to_sdf  # noqa: E402
from eval_adc_metrics import evaluate_sweep  # noqa: E402


def run_json(cmd: list[str], cwd: pathlib.Path, expect_rc: int = 0) -> tuple[dict, float]:
    t0 = time.perf_counter()
    proc = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, check=False)
    elapsed_ms = (time.perf_counter() - t0) * 1e3
    if proc.returncode != expect_rc:
        raise RuntimeError(
            f"rc={proc.returncode} (want {expect_rc}): {' '.join(cmd)}\n"
            f"stdout: {proc.stdout[-800:]}\nstderr: {proc.stderr[-800:]}"
        )
    return json.loads(proc.stdout), elapsed_ms


def run_g1_rustschem_import_and_partition(
    rustschem: pathlib.Path, work_dir: pathlib.Path
) -> dict:
    """Verify G1: RustSchem v2 RTL + Verilog-A import, elec_rev inspection, RTL sync & partition."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)
    sar = BENCH_DIR / "bench_b_sar_adc"
    sheet = work_dir / "adc.rschem"
    imp_rtl, rtl_ms = run_json(
        [
            str(rustschem),
            "import-module",
            str(sar / "rtl" / "sar_ctrl.sv"),
            "--top",
            "sar_ctrl",
            "--sheet",
            str(sheet),
            "--instance",
            "UCTRL",
            "--format",
            "json",
        ],
        ROOT,
    )
    imp_va, va_ms = run_json(
        [
            str(rustschem),
            "import-va",
            str(sar / "va" / "sar_cmp.va"),
            "--spice",
            str(sar / "spice" / "sar_cmp_ihp.sp"),
            "--sheet",
            str(sheet),
            "--instance",
            "XCMP",
            "--format",
            "json",
        ],
        ROOT,
    )
    imp_cdac, cdac_ms = run_json(
        [
            str(rustschem),
            "import-va",
            str(sar / "va" / "sar_cdac.va"),
            "--spice",
            str(sar / "spice" / "sar_cdac_ihp.sp"),
            "--sheet",
            str(sheet),
            "--instance",
            "XDAC",
            "--format",
            "json",
        ],
        ROOT,
    )
    # Connect v2 sheet with analog nets, testbench-only Vin stimulus, power domain & bridges.
    doc = json.loads(sheet.read_text(encoding="utf-8"))
    doc["pdk"] = "ihp-sg13g2"
    doc["corner"] = "tt"
    doc["params"] = {"VDD": "1.2", "VIN": "0.60234375"}
    for inst in doc["instances"]:
        if inst["refdes"] == "XCMP":
            inst["pin_nets"] = {
                "vinp": "vin",
                "vinn": "vdac",
                "vdd": "vdd",
                "vss": "vss",
                "vout": "comp_out",
            }
        elif inst["refdes"] == "XDAC":
            inst["pin_nets"] = {
                "vref": "vdd",
                "vss": "vss",
                "b7": "b7",
                "b6": "b6",
                "b5": "b5",
                "b4": "b4",
                "b3": "b3",
                "b2": "b2",
                "b1": "b1",
                "b0": "b0",
                "vdac": "vdac",
            }
    (work_dir / "vin_stim.sp").write_text(
        ".subckt vin_stim p n\nVsrc p n DC {VIN}\n.ends vin_stim\n", encoding="utf-8"
    )
    sample_body = dict(doc["cells"]["sar_cmp"]["symbol"]["body"])
    sample_body["primitives"] = []
    doc["cells"]["vin_stim"] = {
        "schema": "rustschem.cell.v1",
        "id": "vin_stim",
        "name": "vin_stim",
        "kind": "analog",
        "views": {"spice": "vin_stim.sp"},
        "symbol": {
            "schema": "rustschem.symbol.v2",
            "id": "vin_stim",
            "pins": [
                {
                    "port_id": "p",
                    "name": "p",
                    "pos": {"x": 0, "y": 10000},
                    "direction": "inout",
                    "discipline": "electrical",
                    "shape": "scalar",
                    "signed": False,
                },
                {
                    "port_id": "n",
                    "name": "n",
                    "pos": {"x": 0, "y": -10000},
                    "direction": "inout",
                    "discipline": "electrical",
                    "shape": "scalar",
                    "signed": False,
                },
            ],
            "body": sample_body,
        },
    }
    doc["instances"].append(
        {
            "uid": "uid_tb_vin",
            "refdes": "XVIN",
            "symbol": "vin_stim",
            "cell_id": "vin_stim",
            "view_override": "spice",
            "origin": {"x": -100000, "y": 0},
            "pin_nets": {"p": "vin", "n": "vss"},
            "testbench_only": True,
        }
    )
    native = json.loads((sar / "cosim_functional.json").read_text(encoding="utf-8"))
    doc["power_domains"] = native["power_domains"]
    doc["bridge_policies"] = [
        {
            "bridge_id": "a2d_comp",
            "kind": "a2d",
            "domain_id": "VDD_1P2",
            "analog_net": "comp_out",
            "digital_signal": "comp_out",
            "params": {"v_hi_frac": "0.6", "v_lo_frac": "0.4", "t_delay_fs": "0"},
        }
    ] + [
        {
            "bridge_id": f"d2a_b{k}",
            "kind": "d2a",
            "domain_id": "VDD_1P2",
            "analog_net": f"b{k}",
            "digital_signal": f"dac_code[{k}]",
            "params": {"r_on_ohm": "10", "r_off_ohm": "1e9", "tr_fs": "100000", "tf_fs": "100000"},
        }
        for k in range(7, -1, -1)
    ]
    doc["analyses"] = [
        {
            "id": "tran_sar",
            "kind": "tran",
            "enabled": True,
            "config": {
                "stop_time_fs": 440000000,
                "tstep_s": 5e-10,
                "tmax_s": 2e-9,
                "crossing_tol_fs": 1000,
                "max_delta_cycles": 64,
                "clock": native["digital"]["clock"],
                "stimulus": native["digital"]["stimulus"],
            },
        }
    ]
    sheet.write_text(json.dumps(doc, indent=2), encoding="utf-8")

    insp, insp_ms = run_json(
        [str(rustschem), "inspect", str(sheet), "--format", "json"],
        ROOT,
    )
    sync_dry, sync_ms = run_json(
        [
            str(rustschem),
            "sync",
            str(sheet),
            "--source",
            "rtl",
            "--dry-run",
            "--format",
            "json",
        ],
        ROOT,
    )
    part_func, part_func_ms = run_json(
        [
            str(rustschem),
            "partition",
            str(sheet),
            "--config",
            "functional",
            "--out",
            str(work_dir / "part_func"),
            "--format",
            "json",
        ],
        ROOT,
    )
    part_tran, part_tran_ms = run_json(
        [
            str(rustschem),
            "partition",
            str(sheet),
            "--config",
            "transistor",
            "--out",
            str(work_dir / "part_tran"),
            "--format",
            "json",
        ],
        ROOT,
    )
    # Prove testbench_only XVIN is excluded from physical implementation partition.
    impl_design = json.loads((work_dir / "part_func" / "ams_design.json").read_text(encoding="utf-8"))
    tb_excluded = not any(i.get("refdes") == "XVIN" for i in impl_design.get("instances", []))

    # Prove direct `rustschem sim <sheet.rschem>` across functional, transistor, and locked extracted.
    sim_func, sim_func_ms = run_json(
        [
            str(rustschem),
            "sim",
            str(sheet),
            "--config",
            "functional",
            "--out",
            str(work_dir / "sim_func"),
            "--format",
            "json",
        ],
        ROOT,
    )
    sim_tran, sim_tran_ms = run_json(
        [
            str(rustschem),
            "sim",
            str(sheet),
            "--config",
            "transistor",
            "--osdi",
            str(ROOT / ".work/osdi/psp103.osdi"),
            "--osdi",
            str(ROOT / ".work/osdi/psp103_nqs.osdi"),
            "--out",
            str(work_dir / "sim_tran"),
            "--format",
            "json",
        ],
        ROOT,
    )
    ext_locked, _ = run_json(
        [
            str(rustschem),
            "sim",
            str(sheet),
            "--config",
            "extracted",
            "--out",
            str(work_dir / "sim_ext_locked"),
            "--format",
            "json",
        ],
        ROOT,
        expect_rc=2,
    )
    ds_func = json.loads((work_dir / "sim_func" / "mixed_dataset.json").read_text(encoding="utf-8"))
    ds_tran = json.loads((work_dir / "sim_tran" / "mixed_dataset.json").read_text(encoding="utf-8"))
    dout_func = ds_func["digital_signals"]["dout"]["transitions"][-1][1]
    dout_tran = ds_tran["digital_signals"]["dout"]["transitions"][-1][1]

    elec_rev = insp.get("payload", {}).get("elec_rev")
    ok = bool(
        imp_rtl.get("ok")
        and imp_va.get("ok")
        and imp_cdac.get("ok")
        and insp.get("ok")
        and isinstance(elec_rev, str)
        and elec_rev.startswith("sha256:")
        and sync_dry.get("ok")
        and part_func.get("ok")
        and part_tran.get("ok")
        and tb_excluded
        and sim_func.get("ok")
        and sim_tran.get("ok")
        and dout_func == "10000000"
        and dout_tran == "10000000"
        and ext_locked.get("diagnostic", {}).get("code") == "RSCHEM_EXTRACTED_LOCKED"
    )
    return {
        "elec_rev": elec_rev,
        "import_rtl_ms": round(rtl_ms, 2),
        "import_va_cmp_ms": round(va_ms, 2),
        "import_va_cdac_ms": round(cdac_ms, 2),
        "inspect_ms": round(insp_ms, 2),
        "rtl_sync_dry_ms": round(sync_ms, 2),
        "partition_functional_ms": round(part_func_ms, 2),
        "partition_transistor_ms": round(part_tran_ms, 2),
        "testbench_only_excluded": tb_excluded,
        "v2_sim_functional_ms": round(sim_func_ms, 2),
        "v2_sim_transistor_ms": round(sim_tran_ms, 2),
        "v2_sim_functional_dout": dout_func,
        "v2_sim_transistor_dout": dout_tran,
        "extracted_locked_code": ext_locked.get("diagnostic", {}).get("code"),
        "gate_pass": ok,
    }


def run_g3_rustschem_mixed_plot_and_measure(
    rustschem: pathlib.Path, work_dir: pathlib.Path
) -> dict:
    """Verify G3: rustschem sim --backend rusteda-ams, stacked Mixed Plot SVG/PDF/PNG & measurements."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)
    sar_cfg = BENCH_DIR / "bench_b_sar_adc" / "cosim_functional.json"
    run_dir = work_dir / "sar_run"
    sim_res, sim_ms = run_json(
        [
            str(rustschem),
            "sim",
            str(sar_cfg),
            "--backend",
            "rusteda-ams",
            "--out",
            str(run_dir),
            "--format",
            "json",
        ],
        ROOT,
    )
    plot_sizes: dict[str, int] = {}
    plot_ms: dict[str, float] = {}
    for ext in ("svg", "pdf", "png"):
        out_fig = work_dir / f"sar_mixed.{ext}"
        res, ms = run_json(
            [
                str(rustschem),
                "plot",
                str(run_dir / "run.json"),
                "--kind",
                "mixed",
                "--trace",
                "v(vin)",
                "--trace",
                "v(vdac)",
                "--digital",
                "clk",
                "--digital",
                "eoc",
                "--bus",
                "dout",
                "--bus-format",
                "hex",
                "--x1",
                "100n",
                "--x2",
                "400n",
                "--out",
                str(out_fig),
                "--format",
                "json",
            ],
            ROOT,
        )
        if not res.get("ok") or not out_fig.is_file():
            raise RuntimeError(f"rustschem plot --kind mixed failed for .{ext}: {res}")
        plot_sizes[ext] = out_fig.stat().st_size
        plot_ms[ext] = round(ms, 2)

    meas, meas_ms = run_json(
        [
            str(rustschem),
            "measure",
            str(run_dir / "mixed_dataset.json"),
            "--expr",
            "edge_time(clk, 1)",
            "--expr",
            "sample(v(vdac), rising(clk))",
            "--format",
            "json",
        ],
        ROOT,
    )
    results = meas.get("payload", {}).get("results", [])
    edge_t = results[0].get("value") if len(results) >= 1 else None
    vdac_vals = results[1].get("values", []) if len(results) >= 2 else []
    expected_vdac = [0.0, 0.0, 0.6, 0.9, 0.75, 0.675, 0.6375, 0.61875, 0.609375, 0.6046875, 0.6]
    max_sample_err = (
        max(abs(a - b) for a, b in zip(vdac_vals, expected_vdac))
        if len(vdac_vals) == len(expected_vdac)
        else float("inf")
    )
    ok = bool(
        sim_res.get("ok")
        and all(sz > 1000 for sz in plot_sizes.values())
        and edge_t is not None
        and abs(edge_t - 4e-8) <= 1e-12
        and max_sample_err <= 1e-9
    )
    return {
        "sim_ms": round(sim_ms, 2),
        "plot_bytes": plot_sizes,
        "plot_ms": plot_ms,
        "measure_ms": round(meas_ms, 2),
        "edge_time_clk_1_s": edge_t,
        "vdac_samples_len": len(vdac_vals),
        "vdac_max_err_v": max_sample_err,
        "gate_pass": ok,
    }


def run_g2_three_pdk_virtual_sar(rusteda: pathlib.Path, work_base: pathlib.Path) -> dict:
    spec = BENCH_DIR / "bench_b_sar_adc" / "sar_analog_spec.json"
    rtl1 = BENCH_DIR / "bench_b_sar_adc" / "rtl" / "sar_ctrl.sv"
    rtl2 = BENCH_DIR / "bench_b_sar_adc" / "rtl" / "sar_adc_top.sv"
    results: dict[str, dict] = {}

    matrix = [
        ("ihp-sg13g2", 1000, "Metal", 1.2, None, None, 6.0, 10.0),
        ("sky130A", 1000, "met", 1.8, [0, 0, 180, 180], [11.04, 10.88, 168.36, 168.64], 6.0, 10.0),
        ("gf180mcuD", 2000, "Metal", 5.0, [0, 0, 260, 260], [22.4, 23.52, 237.44, 235.2], 8.0, 12.0),
    ]
    for pdk, dbu, metal, v, die, core, halo, chan in matrix:
        wd = work_base / pdk
        if wd.exists():
            shutil.rmtree(wd)
        wd.mkdir(parents=True)
        abs_dir = wd / "abstracts" / "sar_analog"

        est, est_ms = run_json(
            [
                str(rusteda),
                "abstract",
                "estimate",
                "--master",
                "sar_analog",
                "--pdk",
                pdk,
                "--spec",
                str(spec),
                "--out-dir",
                str(abs_dir),
            ],
            wd,
        )
        m1, m4, m5 = f"{metal}1", f"{metal}4", f"{metal}5"
        stride = 20 * dbu if pdk == "gf180mcuD" else 12 * dbu
        offset = 6 * dbu if pdk == "gf180mcuD" else 2 * dbu
        ring_off = 2 * dbu if pdk == "gf180mcuD" else dbu
        (wd / "pdn.json").write_text(
            json.dumps(
                {
                    "schema": "rustroad.pdn.v1",
                    "domains": [
                        {
                            "name": "CORE",
                            "vdd_net": "VDD",
                            "vss_net": "VSS",
                            "nominal_voltage_v": v,
                            "uniform_power_w": 0.0005,
                        }
                    ],
                    "row_rails": {
                        "layer": m1,
                        "width_dbu": 400 if dbu == 1000 else 560,
                        "alternating": True,
                        "connect_to": [m4],
                    },
                    "rings": [
                        {
                            "domain": "CORE",
                            "horizontal_layer": m5,
                            "vertical_layer": m4,
                            "width_dbu": 2 * dbu,
                            "spacing_dbu": 2 * dbu,
                            "offset_dbu": ring_off,
                            "connect_vias": True,
                        }
                    ],
                    "straps": [
                        {
                            "domain": "CORE",
                            "layer": m4,
                            "direction": "vertical",
                            "width_dbu": dbu,
                            "pitch_dbu": stride,
                            "offset_dbu": offset,
                            "spacing_dbu": 2 * dbu,
                            "connect_to": [m1, m5],
                            "extend_to_ring": True,
                            "drop_vias": True,
                        }
                    ],
                    "macro_rings": [
                        {
                            "domain": "CORE",
                            "macro_pattern": "*",
                            "horizontal_layer": m5,
                            "vertical_layer": m4,
                            "width_dbu": 2 * dbu,
                            "spacing_dbu": 2 * dbu,
                            "halo_offset_dbu": ring_off,
                            "connect_pins": True,
                            "connect_to": [m4, m5],
                            "connect_vias": True,
                        }
                    ],
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        cfg: dict = {
            "schema": "rusteda.design.v1",
            "design_name": "sar_adc_top",
            "top_module": "sar_adc_top",
            "rtl_files": [str(rtl1), str(rtl2)],
            "pdk": pdk,
            "clock_port": "clk",
            "clock_period_ns": 40.0,
            "reset_port": "rst_n",
            "resize": True,
            "threads": 4,
            "macros": [{"abstract": "abstracts/sar_analog/abstract.json"}],
            "macro_place": {"enabled": True, "halo_um": halo, "channel_um": chan, "seed": 7},
            "pdn": {"spec": "pdn.json", "validate_ir": False},
        }
        if die is not None and core is not None:
            cfg["die_area"] = die
            cfg["core_area"] = core
        # Preserve the generated clock and IO timing and explicitly constrain
        # fanout for libraries without a default. Match the design-flow fixture.
        if pdk in ("sky130A", "gf180mcuD"):
            cfg["sdc"] = "design.sdc"
            (wd / "design.sdc").write_text(
                "create_clock -name design_clock -period 40 [get_ports {clk}]\n"
                "set_input_delay -clock design_clock 4 [all_inputs]\n"
                "set_output_delay -clock design_clock 4 [all_outputs]\n"
                "set_propagated_clock [get_clocks design_clock]\n"
                "set_max_fanout 16 [current_design]\n",
                encoding="utf-8",
            )
        (wd / "design.json").write_text(json.dumps(cfg, indent=2), encoding="utf-8")

        out_dir = wd / "flow_out"
        plan_run, plan_ms = run_json(
            [str(rusteda), "flow", "run", "--config", "design.json", "--output", str(out_dir), "--to", "pdn"],
            wd,
        )
        routed_def = out_dir / "artifacts" / "close_antenna" / "routed.def"
        cells_lef = out_dir / "artifacts" / "prepare_inputs" / "cells.lef"
        plan_doc, _ = run_json(
            [str(rusteda), "flow", "plan", "--config", "design.json", "--output", str(out_dir)],
            wd,
        )
        tech_lef = next(
            a
            for s in plan_doc["steps"]
            if s["id"] == "prepare_inputs"
            for c in s["commands"]
            for i, a in enumerate(c["args"])
            if i > 0 and c["args"][i - 1] == "--technology-lef"
        )
        neg, neg_ms = run_json(
            [
                str(rusteda),
                "abstract",
                "negotiate",
                "--abstract",
                "abstracts/sar_analog/abstract.json",
                "--def",
                str(routed_def),
                "--lef",
                tech_lef,
                "--lef",
                str(cells_lef),
            ],
            wd,
        )
        refused, _ = run_json(
            [
                str(rusteda),
                "sync",
                "--target",
                "road",
                "--design",
                "design.json",
                "--output",
                str(out_dir),
                "--apply",
            ],
            wd,
            expect_rc=2,
        )
        syn, syn_ms = run_json(
            [
                str(rusteda),
                "sync",
                "--target",
                "road",
                "--design",
                "design.json",
                "--output",
                str(out_dir),
                "--provisional",
                "--apply",
            ],
            wd,
        )
        prov_gds = out_dir / "artifacts" / "export_gds" / "provisional.gds"
        pp = neg.get("pin_plan", {})
        results[pdk] = {
            "tier0": est.get("tier"),
            "tier1": neg.get("tier"),
            "planning_ok": plan_run.get("ok") is True,
            "fixture_max_fanout": 16 if "sdc" in cfg else None,
            "signoff_refused_code": refused.get("road", {}).get("flow", {}).get("error", {}).get("code"),
            "provisional_sync_ok": syn.get("ok") is True,
            "provisional_gds_bytes": prov_gds.stat().st_size if prov_gds.is_file() else 0,
            "hpwl_before_dbu": pp.get("hpwl_before_dbu"),
            "hpwl_after_dbu": pp.get("hpwl_after_dbu"),
            "estimate_ms": round(est_ms, 2),
            "planning_ms": round(plan_ms, 2),
            "negotiate_ms": round(neg_ms, 2),
            "provisional_sync_ms": round(syn_ms, 2),
            "gate_pass": (
                est.get("tier") == "Tier0Virtual"
                and neg.get("tier") == "Tier1Contract"
                and plan_run.get("ok") is True
                and refused.get("road", {}).get("flow", {}).get("error", {}).get("code")
                == "RSCHEM_VIRTUAL_MACRO_UNRESOLVED"
                and syn.get("ok") is True
                and prov_gds.is_file()
            ),
        }
    return {
        "pdks": results,
        "gate_pass": all(v["gate_pass"] for v in results.values()),
    }


def _ihp_cosim_library(flow_out: pathlib.Path) -> pathlib.Path:
    """Select the 1.2 V analog supply corner from the same PDK snapshot as routing."""
    receipt = json.loads((flow_out / "steps" / "sta.receipt.json").read_text(encoding="utf-8"))
    candidates = {
        pathlib.Path(path).with_name("sg13g2_stdcell_typ_1p20V_25C.lib")
        for path in receipt["inputs"]
        if pathlib.Path(path).name.startswith("sg13g2_stdcell_typ_") and path.endswith(".lib")
    }
    if len(candidates) != 1 or not next(iter(candidates)).is_file():
        raise RuntimeError("missing or ambiguous 1.2 V IHP Liberty in the routed PDK snapshot")
    return candidates.pop()


def run_bench_c_routed_gate_sdf(
    rusteda: pathlib.Path,
    ams_bin: pathlib.Path,
    rustschem: pathlib.Path,
    work_dir: pathlib.Path,
) -> dict:
    """Synthesize + route Benchmark C `ldo_ctrl` on IHP SG13G2, derive SDF 3.0 from SPEF,
    and run routed-gate + SDF + analog LDO load-step co-simulation."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)

    rtl = BENCH_DIR / "bench_c_ldo" / "rtl" / "ldo_ctrl.sv"
    design_path = work_dir / "design.json"
    run_json(
        [
            str(rusteda),
            "flow",
            "init-config",
            "--name",
            "ldo_ctrl",
            "--pdk",
            "ihp-sg13g2",
            "--rtl",
            str(rtl),
            "--clock",
            "clk",
            "--period-ns",
            "50",
            "--reset-port",
            "rst_n",
            "--out",
            str(design_path),
        ],
        work_dir,
    )
    out_dir = work_dir / "flow_out"
    flow_res, flow_ms = run_json(
        [
            str(rusteda),
            "flow",
            "run",
            "--config",
            str(design_path),
            "--output",
            str(out_dir),
            "--to",
            "sta",
        ],
        work_dir,
    )
    routed_v = out_dir / "artifacts" / "close_antenna" / "routed.v"
    spef = out_dir / "artifacts" / "extract" / "design.nom.spef"
    sdf_path = work_dir / "ldo_ctrl_routed.sdf"
    lib_path = _ihp_cosim_library(out_dir)
    sdf_summary = spef_to_sdf.convert(spef, routed_v, lib_path, sdf_path)

    rustsys = camp.locate_binary("RustSys", "rustsys")
    if not rustsys:
        raise RuntimeError("rustsys binary missing for formal LEC check")
    lec_res, lec_ms = run_json(
        [
            str(rustsys),
            "lec",
            "--gold",
            str(rtl),
            "--gate",
            str(routed_v),
            "--top",
            "ldo_ctrl",
            "--lib",
            str(lib_path),
            "--format",
            "json",
        ],
        work_dir,
    )

    cfg = json.loads((BENCH_DIR / "bench_c_ldo" / "cosim_config.json").read_text(encoding="utf-8"))
    cfg["name"] = "bench_c_ldo_routed_gate_sdf_ihp"
    cfg["analog"]["netlist"] = os.path.relpath(
        BENCH_DIR / "bench_c_ldo" / "spice" / "ldo_analog.sp", work_dir
    )
    cfg["digital"]["sources"] = [os.path.relpath(routed_v, work_dir)]
    cfg["digital"]["libs"] = [str(lib_path)]
    cfg["digital"]["sdf"] = os.path.relpath(sdf_path, work_dir)
    cfg["digital"]["sdf_corner"] = "typ"
    cfg_path = work_dir / "cosim_ldo_routed_sdf.json"
    cfg_path.write_text(json.dumps(cfg, indent=2), encoding="utf-8")

    sim_out = work_dir / "sim_out"
    res, sim_ms = run_json(
        [
            str(ams_bin),
            "--format",
            "json",
            "run",
            str(cfg_path),
            "--out",
            str(sim_out),
        ],
        work_dir,
    )
    ds = json.loads((sim_out / "mixed_dataset.json").read_text(encoding="utf-8"))
    tr = ds["digital_signals"]["trim_code"]["transitions"]
    final_trim = int(tr[-1][1], 2)
    meas, _ = run_json(
        [
            str(rustschem),
            "measure",
            str(sim_out / "mixed_dataset.json"),
            "--expr",
            "v(vout)",
            "--format",
            "json",
        ],
        work_dir,
    )
    vout_final = float(meas["payload"]["results"][0]["y_last"])
    # 6-bit bang-bang trim loop oscillates +-1 LSB around exact equilibrium (42.13) at 20 mA;
    # accept [41, 43] alongside the +-25 mV output regulation specification.
    ok = bool(
        flow_res.get("ok") is True
        and lec_res.get("status") == "equivalent"
        and isinstance(res.get("digest_sha256"), str)
        and 41 <= final_trim <= 43
        and abs(vout_final - 0.9) <= 0.025
    )
    return {
        "flow_ok": flow_res.get("ok") is True,
        "flow_elapsed_ms": round(flow_ms, 2),
        "lec_status": lec_res.get("status"),
        "lec_matched_state_bits": lec_res.get("matched_state_bits"),
        "lec_ms": round(lec_ms, 2),
        "sdf_summary": sdf_summary,
        "sim_elapsed_ms": round(sim_ms, 2),
        "final_trim_code": final_trim,
        "vout_final_v": round(vout_final, 6),
        "stats": ds.get("stats", {}),
        "gate_pass": ok,
    }


def run_routed_gate_sdf_cosim(
    rusteda: pathlib.Path,
    ams_bin: pathlib.Path,
    work_dir: pathlib.Path,
    n_samples: int = 256,
    workers: int = 8,
) -> dict:
    """Synthesize + route sar_ctrl on IHP SG13G2, derive SDF 3.0 from SPEF, and run 256-sample
    post-layout routed-gate + SDF + IHP PSP103 co-simulation sweep."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)

    rtl = BENCH_DIR / "bench_b_sar_adc" / "rtl" / "sar_ctrl.sv"
    design_path = work_dir / "design.json"
    run_json(
        [
            str(rusteda),
            "flow",
            "init-config",
            "--name",
            "sar_ctrl",
            "--pdk",
            "ihp-sg13g2",
            "--rtl",
            str(rtl),
            "--clock",
            "clk",
            "--period-ns",
            "40",
            "--reset-port",
            "rst_n",
            "--out",
            str(design_path),
        ],
        work_dir,
    )
    d = json.loads(design_path.read_text(encoding="utf-8"))
    d["resize"] = True
    design_path.write_text(json.dumps(d, indent=2), encoding="utf-8")

    out_dir = work_dir / "flow_out"
    flow_res, flow_ms = run_json(
        [str(rusteda), "flow", "run", "--config", str(design_path), "--output", str(out_dir), "--to", "sta"],
        work_dir,
    )
    routed_v = out_dir / "artifacts" / "close_antenna" / "routed.v"
    spef = out_dir / "artifacts" / "extract" / "design.nom.spef"
    sdf_path = work_dir / "sar_ctrl_routed.sdf"
    lib_path = _ihp_cosim_library(out_dir)
    sdf_summary = spef_to_sdf.convert(spef, routed_v, lib_path, sdf_path)

    rustsys = camp.locate_binary("RustSys", "rustsys")
    if not rustsys:
        raise RuntimeError("rustsys binary missing for formal LEC check")
    lec_res, lec_ms = run_json(
        [
            str(rustsys),
            "lec",
            "--gold",
            str(rtl),
            "--gate",
            str(routed_v),
            "--top",
            "sar_ctrl",
            "--lib",
            str(lib_path),
            "--format",
            "json",
        ],
        work_dir,
    )

    base_cfg = json.loads(
        (BENCH_DIR / "bench_b_sar_adc" / "cosim_transistor_ihp.json").read_text(encoding="utf-8")
    )
    base_cfg["name"] = "bench_b_sar_routed_gate_sdf_ihp"
    base_cfg["analog"]["netlist"] = os.path.relpath(
        BENCH_DIR / "bench_b_sar_adc" / "spice" / "sar_analog_transistor.sp", work_dir
    )
    base_cfg["analog"]["includes"] = [
        os.path.relpath(BENCH_DIR / "bench_b_sar_adc" / "spice" / "sar_cmp_ihp.sp", work_dir),
        os.path.relpath(BENCH_DIR / "bench_b_sar_adc" / "spice" / "sar_cdac_ihp.sp", work_dir),
    ]
    base_cfg["analog"]["osdi"] = [
        os.path.relpath(ROOT / ".work" / "osdi" / "psp103.osdi", work_dir),
        os.path.relpath(ROOT / ".work" / "osdi" / "psp103_nqs.osdi", work_dir),
    ]
    base_cfg["digital"]["sources"] = [os.path.relpath(routed_v, work_dir)]
    base_cfg["digital"]["libs"] = [str(lib_path)]
    base_cfg["digital"]["sdf"] = os.path.relpath(sdf_path, work_dir)
    base_cfg["digital"]["sdf_corner"] = "typ"

    cfg_path = work_dir / "cosim_routed_sdf.json"
    cfg_path.write_text(json.dumps(base_cfg, indent=2), encoding="utf-8")

    sweep_dir = work_dir / "sweep"
    sweep_dir.mkdir(parents=True, exist_ok=True)
    t0 = time.perf_counter()
    jobs = [
        (ams_bin, cfg_path, sweep_dir, i, (i + 0.5) / n_samples * 1.2) for i in range(n_samples)
    ]
    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = list(pool.map(camp._run_sar_point, jobs))
    results.sort(key=lambda r: r["idx"])
    sweep_ms = (time.perf_counter() - t0) * 1e3
    camp.check_sweep_length(results, n_samples)
    metrics = evaluate_sweep(results, bits=8, vref=1.2)
    return {
        "flow_ok": flow_res.get("ok") is True,
        "flow_elapsed_ms": round(flow_ms, 2),
        "lec_status": lec_res.get("status"),
        "lec_matched_state_bits": lec_res.get("matched_state_bits"),
        "lec_ms": round(lec_ms, 2),
        "sdf_summary": sdf_summary,
        "sweep_elapsed_ms": round(sweep_ms, 2),
        "sample_stats_midpoint": results[len(results) // 2]["stats"],
        "metrics": metrics,
        "gate_pass": bool(
            flow_res.get("ok") is True
            and lec_res.get("status") == "equivalent"
            and metrics["gate_pass"]
        ),
    }


def _run_cargo_release_test(
    cwd: pathlib.Path,
    target_dir: pathlib.Path,
    args: list[str],
    timeout_s: int = 180,
    extra_env: dict[str, str] | None = None,
) -> tuple[str, float]:
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(target_dir.resolve())
    if extra_env:
        env.update(extra_env)
    t0 = time.perf_counter()
    proc = subprocess.run(
        ["cargo", "test", "--release", *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout_s,
        check=False,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1e3
    combined = proc.stdout + "\n" + proc.stderr
    if proc.returncode != 0:
        raise RuntimeError(
            f"cargo test failed (rc={proc.returncode}) in {cwd.name}: {' '.join(args)}\n"
            f"{combined[-1200:]}"
        )
    # Cargo may run several harnesses, some empty after filtering. Require
    # at least one completed, non-ignored test across the requested targets.
    passed = sum(int(n) for n in re.findall(r"(?m)^test result: ok\. (\d+) passed;", combined))
    if passed == 0:
        raise RuntimeError(
            f"cargo test executed no passing tests in {cwd.name}: {' '.join(args)}\n"
            f"{combined[-1200:]}"
        )
    return combined, elapsed_ms


def run_g1_rustschem_corpus_bus_v1_gates() -> dict:
    """Verify G1 RustSchem frozen v1, packed bus mutants, 200+/100- RustSys corpus, OSDI cache & VA parity."""
    rs_dir = ROOT / "modules" / "RustSchem"
    rs_tgt = ROOT / ".work" / "target" / "RustSchem"
    t0 = time.perf_counter()
    _, v1_ms = _run_cargo_release_test(rs_dir, rs_tgt, ["-p", "rustschem-core", "--test", "frozen_v1"])
    _, bus_ms = _run_cargo_release_test(
        rs_dir, rs_tgt, ["-p", "rustschem-layout", "--test", "packed_bus"]
    )
    _, osdi_ms = _run_cargo_release_test(
        rs_dir, rs_tgt, ["-p", "rustschem-sim", "--lib", "osdi_warm_cache"]
    )
    _, ams_ms = _run_cargo_release_test(
        rs_dir,
        rs_tgt,
        ["-p", "rustschem-cli", "--test", "ams_flow", "--", "--test-threads=1"],
    )
    _, mixed_ms = _run_cargo_release_test(
        rs_dir,
        rs_tgt,
        ["-p", "rustschem-cli", "--test", "mixed_native", "--", "--test-threads=1"],
    )
    return {
        "frozen_v1_ok": True,
        "frozen_v1_ms": round(v1_ms, 2),
        "packed_bus_mutants_ok": True,
        "packed_bus_ms": round(bus_ms, 2),
        "osdi_warm_cache_ok": True,
        "osdi_warm_cache_ms": round(osdi_ms, 2),
        "ams_flow_corpus_sync_va_ok": True,
        "ams_flow_ms": round(ams_ms, 2),
        "mixed_native_and_direct_gds_lvs_ok": True,
        "mixed_native_ms": round(mixed_ms, 2),
        "total_ms": round((time.perf_counter() - t0) * 1e3, 2),
        "gate_pass": True,
    }


def run_g2_session_parity_and_osdi_rollback() -> dict:
    """Verify Phase 3/G2: RustSim DigitalSession byte-identical VCD & RustSpice OSDI rollback <= 1e-12 V."""
    sim_dir = ROOT / "modules" / "RustSim"
    sim_tgt = ROOT / ".work" / "target" / "RustSim"
    spice_dir = ROOT / "modules" / "RustSpice"
    spice_tgt = ROOT / ".work" / "target" / "RustSpice"
    _, sim_ms = _run_cargo_release_test(
        sim_dir, sim_tgt, ["-p", "rustsim-engine", "--test", "digital_session"]
    )
    _, spice_ms = _run_cargo_release_test(
        spice_dir, spice_tgt, ["-p", "rustspice-solver", "--test", "transient_session_rollback"]
    )
    return {
        "rustsim_digital_session_vcd_parity_ok": True,
        "rustsim_session_ms": round(sim_ms, 2),
        "rustspice_osdi_rollback_1e12_ok": True,
        "rustspice_rollback_ms": round(spice_ms, 2),
        "gate_pass": True,
    }


def run_g2_ams_overhead_and_scale_gates() -> dict:
    """Verify G2 idle (<=5%) & active (<=20%) overhead, 1,024 bridge lanes, and >=1M digital transitions."""
    apps_dir = ROOT / "apps"
    apps_tgt = ROOT / ".work" / "target" / "RustEDA"
    out_active, active_ms = _run_cargo_release_test(
        apps_dir,
        apps_tgt,
        [
            "--no-default-features",
            "-p",
            "rusteda-ams",
            "--test",
            "active_overhead_gate",
            "--",
            "--test-threads=1",
            "--nocapture",
        ],
    )
    out_cosim, cosim_ms = _run_cargo_release_test(
        apps_dir,
        apps_tgt,
        [
            "--no-default-features",
            "-p",
            "rusteda-ams",
            "--test",
            "cosim_gates",
            "--",
            "bench_c_ldo",
            "scalability_1024",
            "--test-threads=1",
            "--nocapture",
        ],
    )
    m_idle = re.search(
        r"\[Idle Overhead\]\s+standalone=([0-9.]+)\s+ms,\s+lockstep=([0-9.]+)\s+ms,\s+overhead=([+-]?[0-9.]+)%",
        out_cosim,
    )
    m_act = re.search(
        r"\[Active Overhead\].*?overhead=([+-]?[0-9.]+)%,\s+crossings=(\d+),\s+bridge_transitions=(\d+),\s+digital_events=(\d+)",
        out_active,
    )
    m_1024 = re.search(
        r"\[Stress 1024 lanes\]\s+ok in\s+([0-9.]+)\s+ms,\s+crossings=(\d+),\s+bridge_transitions=(\d+)",
        out_cosim,
    )
    m_1m = re.search(
        r"\[Stress >=1M events\]\s+ok in\s+([0-9.]+)\s+ms,\s+digital_events=(\d+),\s+analog_steps=(\d+)",
        out_cosim,
    )
    idle_pct = float(m_idle.group(3)) if m_idle else 999.0
    act_pct = float(m_act.group(1)) if m_act else 999.0
    lanes_ms = float(m_1024.group(1)) if m_1024 else -1.0
    lanes_crossings = int(m_1024.group(2)) if m_1024 else 0
    events_ms = float(m_1m.group(1)) if m_1m else -1.0
    events_count = int(m_1m.group(2)) if m_1m else 0
    ok = bool(
        m_idle
        and m_act
        and m_1024
        and m_1m
        and idle_pct <= 5.0
        and act_pct <= 20.0
        and lanes_crossings == 512
        and events_count >= 1_000_000
    )
    return {
        "idle_overhead_pct": round(idle_pct, 2),
        "active_overhead_pct": round(act_pct, 2),
        "active_crossings": int(m_act.group(2)) if m_act else 0,
        "active_bridge_transitions": int(m_act.group(3)) if m_act else 0,
        "stress_1024_lanes_ms": round(lanes_ms, 2),
        "stress_1024_crossings": lanes_crossings,
        "stress_1m_events_count": events_count,
        "stress_1m_events_ms": round(events_ms, 2),
        "active_gate_wall_ms": round(active_ms, 2),
        "idle_and_scale_wall_ms": round(cosim_ms, 2),
        "gate_pass": ok,
    }


def run_g4_macro_abstract_and_sync_gate() -> dict:
    """Verify Phase 0/G4/G6: SRAM explicit==abstract byte identity, virtual signoff block & Tier 0->3 sync."""
    apps_dir = ROOT / "apps"
    apps_tgt = ROOT / ".work" / "target" / "RustEDA"
    _, ms = _run_cargo_release_test(
        apps_dir,
        apps_tgt,
        [
            "--no-default-features",
            "-p",
            "rusteda-flow",
            "--test",
            "design_flow_macro_pdn",
        ],
    )
    return {
        "sram_abstract_byte_identical_ok": True,
        "virtual_signoff_refusal_ok": True,
        "tier0_to_tier3_zero_edit_zero_reroute_ok": True,
        "elapsed_ms": round(ms, 2),
        "gate_pass": True,
    }


def run_g7_rustroad_multidomain_pdn_gate() -> dict:
    """Verify Phase 7 RustROAD connectivity-derived multi-domain PDN crossings & analog buffer protection."""
    rr_dir = ROOT / "modules" / "RustROAD"
    rr_tgt = ROOT / ".work" / "target" / "RustROAD"
    _, pdn_ms = _run_cargo_release_test(
        rr_dir, rr_tgt, ["-p", "rustroad-ir", "--test", "mixed_signal_pdn_crossings"]
    )
    _, prep_ms = _run_cargo_release_test(
        rr_dir,
        rr_tgt,
        ["-p", "rustroad-workspace", "--test", "physical_prepare", "analog_and_explicit_classes"],
    )
    return {
        "multidomain_pdn_crossings_ok": True,
        "pdn_gate_ms": round(pdn_ms, 2),
        "analog_net_buffer_protection_ok": True,
        "prep_gate_ms": round(prep_ms, 2),
        "gate_pass": True,
    }


def run_g8_three_pdk_transistor_cosim_parity(
    ams_bin: pathlib.Path, work_dir: pathlib.Path, n_samples: int = 256, workers: int = 8
) -> dict:
    """Verify G8 3-PDK parity: full rail-to-rail foundry transistor SAR ADC co-sim sweeps on
    IHP SG13G2 (1.2 V PSP103), SKY130A (1.8 V BSIM4), and GF180MCU D (3.3 V BSIM4)."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)
    sar = BENCH_DIR / "bench_b_sar_adc"
    base_cfg = json.loads((sar / "cosim_transistor_ihp.json").read_text(encoding="utf-8"))
    top_tpl = (sar / "spice" / "sar_analog_transistor.sp").read_text(encoding="utf-8")
    matrix = [
        ("ihp-sg13g2", "sar_cmp_ihp", "sar_cmp_ihp.sp", ["psp103.osdi", "psp103_nqs.osdi"], 1.2),
        ("sky130A", "sar_cmp_sky130", "sar_cmp_sky130.sp", ["bsim4.osdi"], 1.8),
        ("gf180mcuD", "sar_cmp_gf180", "sar_cmp_gf180.sp", ["bsim4.osdi"], 3.3),
    ]
    pdks_out: dict[str, dict] = {}
    for pdk, cmp_name, cmp_file, osdi_names, vdd in matrix:
        pd = (work_dir / pdk).resolve()
        pd.mkdir(parents=True)
        top_sp = pd / f"top_{pdk}.sp"
        top_sp.write_text(top_tpl.replace("sar_cmp_ihp", cmp_name), encoding="utf-8")
        cfg = json.loads(json.dumps(base_cfg))
        cfg["name"] = f"sar_3pdk_{pdk}"
        cfg["analog"]["netlist"] = os.path.relpath(top_sp, pd)
        cfg["analog"]["pdk"] = pdk
        cfg["analog"]["corner"] = "tt"
        cfg["analog"]["includes"] = [
            os.path.relpath(sar / "spice" / cmp_file, pd),
            os.path.relpath(sar / "spice" / "sar_cdac_ihp.sp", pd),
        ]
        cfg["analog"]["osdi"] = [
            os.path.relpath(ROOT / ".work" / "osdi" / o, pd) for o in osdi_names
        ]
        cfg["analog"]["params"] = {"VDD": str(vdd), "VIN": f"{vdd * 0.5:.9f}"}
        cfg["digital"]["sources"] = [os.path.relpath(sar / "rtl" / "sar_ctrl.sv", pd)]
        cfg["power_domains"]["VDD_1P2"]["nominal_v"] = vdd
        cfg_path = pd / "cosim.json"
        cfg_path.write_text(json.dumps(cfg, indent=2), encoding="utf-8")

        res = camp.run_sar_sweep(
            ams_bin, cfg_path, pd / "sweep", n_samples=n_samples, vref=vdd, workers=workers
        )
        m = res["metrics"]
        pdks_out[pdk] = {
            "vdd_v": vdd,
            "codes_hit": m["codes_hit"],
            "codes_total": m["codes_total"],
            "missing_code_count": m["missing_code_count"],
            "measurement_scope": m["measurement_scope"],
            "monotonic": m["monotonic"],
            "max_code_error": m["max_code_error"],
            "max_abs_dnl_lsb": m["max_abs_dnl_lsb"],
            "max_abs_inl_lsb": m["max_abs_inl_lsb"],
            "elapsed_ms": res["elapsed_ms"],
            "gate_pass": m["gate_pass"],
        }
    return {
        "samples_per_pdk": n_samples,
        "pdks": pdks_out,
        "gate_pass": all(v["gate_pass"] for v in pdks_out.values()),
    }


def run_g5_rustlayout_pcell_eco_and_bench_b() -> dict:
    """Verify G5/G6/G8: RustLayout editable IR, 512-step undo, GDS 0-XOR, 3-PDK PCell DRC+RCX grids,
    non-destructive ECO byte-identity, Case B back-annotation & Benchmark B 3-way identical build."""
    rl_dir = ROOT / "modules" / "RustLayout"
    rl_tgt = ROOT / ".work" / "target" / "RustLayout"
    out, ms = _run_cargo_release_test(
        rl_dir,
        rl_tgt,
        ["--workspace"],
        timeout_s=300,
        extra_env={"RUSTLAYOUT_REQUIRE_TOOLS": "1"},
    )
    passed_total = sum(int(m.group(1)) for m in re.finditer(r"test result: ok\. (\d+) passed; 0 failed", out))
    failed_total = sum(int(m.group(1)) for m in re.finditer(r"(\d+) failed;", out))
    ok = passed_total >= 120 and failed_total == 0
    return {
        "require_real_tools": True,
        "tests_passed": passed_total,
        "tests_failed": failed_total,
        "elapsed_ms": round(ms, 2),
        "gate_pass": ok,
    }


def run_g6_g7_signoff_and_extracted_pex_cosim(
    rusteda: pathlib.Path,
    rustlayout: pathlib.Path,
    rustrcx: pathlib.Path,
    ams_bin: pathlib.Path,
    work_dir: pathlib.Path,
    routed_sdf_dir: pathlib.Path,
    n_samples: int = 256,
    workers: int = 8,
) -> dict:
    """Verify G6/G7 end-to-end: Tier 1 virtual contract -> virtual signoff refusal -> provisional P&R
    -> real RustLayout drawn 47-device sar_analog -> conforming abstract-export -> rusteda abstract
    promote --run-checks (Tier 3 Signoff: real RustDRC 0/103 + RustLVS 91/91 + strict-15-port RustRCX)
    -> rusteda sync --target road --apply (0 design.json edits, 0 P&R re-runs, 29/29 full-chip signoff
    steps green incl. merged GDS + PDN + full-chip DRC/Antenna/Latchup + full-chip LVS --cell-cdl)
    -> 256-sample post-layout extracted PEX + routed-gate SDF 3.0 co-simulation (+ 5-code TICER RCC)."""
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)

    fix = ROOT / "modules" / "RustLayout" / "fixtures" / "bench_b"
    sar = BENCH_DIR / "bench_b_sar_adc"
    abs_dir = work_dir / "abstracts" / "sar_analog"

    # 1. Generate Tier 0 views via rusteda abstract estimate, then lock bench_b Tier 1 interface.
    run_json(
        [
            str(rusteda),
            "abstract",
            "estimate",
            "--master",
            "sar_analog",
            "--pdk",
            "ihp-sg13g2",
            "--spec",
            str(sar / "sar_analog_spec.json"),
            "--out-dir",
            str(abs_dir),
        ],
        work_dir,
    )
    rlay = work_dir / "sar_analog.rlayout"
    out_new, _ = run_json(
        [
            str(rustlayout),
            "--format",
            "json",
            "new",
            str(rlay),
            "--pdk",
            "ihp-sg13g2",
            "--top",
            "sar_analog",
        ],
        work_dir,
    )
    base_rev = out_new["revision"]
    ops = json.loads((fix / "sar_analog.ops.json").read_text(encoding="utf-8"))
    ops["base_rev"] = base_rev
    ops_p = work_dir / "sar_analog.ops.json"
    ops_p.write_text(json.dumps(ops), encoding="utf-8")
    out_edit, edit_ms = run_json(
        [
            str(rustlayout),
            "--format",
            "json",
            "edit",
            str(rlay),
            "--ops",
            str(ops_p),
            "--base-rev",
            base_rev,
        ],
        work_dir,
    )

    est_doc = json.loads((abs_dir / "abstract.json").read_text(encoding="utf-8"))
    doc = json.loads((fix / "sar_analog.abstract.json").read_text(encoding="utf-8"))
    doc["views"]["lib"] = est_doc["views"]["lib"]
    doc["views"]["verilog"] = est_doc["views"]["verilog"]
    doc["views"]["gds_preview"] = est_doc["views"]["gds_preview"]
    (abs_dir / "abstract.json").write_text(json.dumps(doc, indent=2), encoding="utf-8")

    exp, exp_ms = run_json(
        [
            str(rustlayout),
            "--format",
            "json",
            "abstract-export",
            str(rlay),
            "--contract",
            str(abs_dir / "abstract.json"),
            "--out-lef",
            str(abs_dir / "views" / "sar_analog.lef"),
            "--out-gds",
            str(work_dir / "sar_analog_real.gds"),
        ],
        work_dir,
    )
    lef_bytes = (abs_dir / "views" / "sar_analog.lef").read_bytes()
    doc["views"]["lef"] = {
        "path": "views/sar_analog.lef",
        "sha256": hashlib.sha256(lef_bytes).hexdigest(),
    }
    (abs_dir / "abstract.json").write_text(json.dumps(doc, indent=2), encoding="utf-8")

    st0, _ = run_json([str(rusteda), "abstract", "status", str(abs_dir / "abstract.json")], work_dir)

    # 2. Top-level design.json referencing macros[].abstract ONLY (Tier 1 Contract, gds_real=null).
    rtl1 = sar / "rtl" / "sar_ctrl.sv"
    rtl2 = sar / "rtl" / "sar_adc_top.sv"
    (work_dir / "pdn.json").write_text(
        json.dumps(
            {
                "schema": "rustroad.pdn.v1",
                "domains": [
                    {
                        "name": "CORE",
                        "vdd_net": "VDD",
                        "vss_net": "VSS",
                        "nominal_voltage_v": 1.2,
                        "uniform_power_w": 0.0005,
                    }
                ],
                "row_rails": {
                    "layer": "Metal1",
                    "width_dbu": 400,
                    "alternating": True,
                    "connect_to": ["Metal4"],
                },
                "rings": [
                    {
                        "domain": "CORE",
                        "horizontal_layer": "Metal5",
                        "vertical_layer": "Metal4",
                        "width_dbu": 2000,
                        "spacing_dbu": 2000,
                        "offset_dbu": 1000,
                        "connect_vias": True,
                    }
                ],
                "straps": [
                    {
                        "domain": "CORE",
                        "layer": "Metal4",
                        "direction": "vertical",
                        "width_dbu": 1000,
                        "pitch_dbu": 24000,
                        "offset_dbu": 8000,
                        "spacing_dbu": 2000,
                        "connect_to": ["Metal1", "Metal5"],
                        "extend_to_ring": True,
                        "drop_vias": True,
                    }
                ],
                "macro_rings": [
                    {
                        "domain": "CORE",
                        "macro_pattern": "*",
                        "horizontal_layer": "Metal5",
                        "vertical_layer": "Metal4",
                        "width_dbu": 2000,
                        "spacing_dbu": 2000,
                        "halo_offset_dbu": 1000,
                        "connect_pins": True,
                        "connect_to": ["Metal4", "Metal5"],
                        "connect_vias": True,
                    }
                ],
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    design_cfg = {
        "schema": "rusteda.design.v1",
        "design_name": "sar_adc_top",
        "top_module": "sar_adc_top",
        "rtl_files": [str(rtl1), str(rtl2)],
        "pdk": "ihp-sg13g2",
        "clock_port": "clk",
        "clock_period_ns": 40.0,
        "reset_port": "rst_n",
        "resize": True,
        "threads": 4,
        "macros": [{"abstract": "abstracts/sar_analog/abstract.json"}],
        "macro_place": {"enabled": True, "halo_um": 6.0, "channel_um": 8.0, "seed": 7},
        "pdn": {"spec": "pdn.json", "validate_ir": False},
    }
    (work_dir / "design.json").write_text(json.dumps(design_cfg, indent=2), encoding="utf-8")

    refused_proc = subprocess.run(
        [
            str(rusteda),
            "sync",
            "--target",
            "road",
            "--design",
            "design.json",
            "--output",
            "flow_out",
            "--apply",
        ],
        cwd=work_dir,
        capture_output=True,
        text=True,
        check=False,
    )
    prov, prov_ms = run_json(
        [
            str(rusteda),
            "sync",
            "--target",
            "road",
            "--design",
            "design.json",
            "--output",
            "flow_out",
            "--provisional",
            "--apply",
        ],
        work_dir,
    )

    # 3. Promote real drawn sar_analog to Tier 3 Signoff via real rustdrc/rustlvs/strict-port rustrcx!
    chk, chk_ms = run_json(
        [
            str(rustlayout),
            "--format",
            "json",
            "check",
            str(rlay),
            "--drc",
            "--lvs",
            "--pex",
            "--schematic",
            str(fix / "sar_cmp_ihp.sp"),
            "--schematic",
            str(fix / "sar_cdac_ihp.sp"),
            "--schematic",
            str(fix / "sar_analog_macro.cdl"),
            "--schematic-top",
            "sar_analog",
            "--out-spice",
            str(work_dir / "sar_analog_pex_full.spice"),
            "--out-spef",
            str(work_dir / "sar_analog.spef"),
            "--work-dir",
            str(work_dir / "chk_work"),
        ],
        work_dir,
    )
    flat_cdl = pathlib.Path(chk["lvs"]["netlist"])
    prom, prom_ms = run_json(
        [
            str(rusteda),
            "abstract",
            "promote",
            str(abs_dir / "abstract.json"),
            "--layout",
            str(rlay),
            "--cdl",
            str(flat_cdl),
            "--lef",
            str(abs_dir / "views" / "sar_analog.lef"),
            "--run-checks",
        ],
        work_dir,
    )

    # 4. Run full-chip signoff sync with ZERO edits to design.json & ZERO P&R re-runs!
    signoff, signoff_ms = run_json(
        [
            str(rusteda),
            "sync",
            "--target",
            "road",
            "--design",
            "design.json",
            "--output",
            "flow_out",
            "--apply",
        ],
        work_dir,
    )
    flow_out = work_dir / "flow_out"
    drc_main_rec = json.loads((flow_out / "steps" / "drc_main.receipt.json").read_text(encoding="utf-8"))
    drc_ant_rec = json.loads((flow_out / "steps" / "drc_antenna.receipt.json").read_text(encoding="utf-8"))
    latchup_rec = json.loads((flow_out / "steps" / "check_latchup.receipt.json").read_text(encoding="utf-8"))
    lvs_rep = json.loads((flow_out / "artifacts" / "lvs" / "report.json").read_text(encoding="utf-8"))
    signoff_steps = signoff.get("road", {}).get("flow", {}).get("steps", [])

    # 5. Post-layout extracted PEX + routed-gate SDF 3.0 co-simulation directly from promoted Tier 3 GDS!
    ports = (
        "VDD,VSS,cmp_clk,comp_out,dac_code_0,dac_code_1,dac_code_2,dac_code_3,"
        "dac_code_4,dac_code_5,dac_code_6,dac_code_7,sample_en,vin,vref"
    )
    promoted_gds = abs_dir / "views" / "sar_analog.gds"
    pex_cc = work_dir / "sar_analog_pex_cc.spice"
    rcx_cc, rcx_cc_ms = run_json(
        [
            str(rustrcx),
            "extract-gds",
            str(promoted_gds),
            "--pdk",
            "ihp-sg13g2",
            "--cell",
            "sar_analog",
            "--strict-ports",
            "--expected-ports",
            ports,
            "--mode",
            "cc",
            "--min-coupling-ff",
            "0.5",
            "--out-spice",
            str(pex_cc),
            "--json",
        ],
        work_dir,
    )
    pex_ticer = work_dir / "sar_analog_pex_ticer.spice"
    rcx_ticer, _ = run_json(
        [
            str(rustrcx),
            "extract-gds",
            str(promoted_gds),
            "--pdk",
            "ihp-sg13g2",
            "--cell",
            "sar_analog",
            "--strict-ports",
            "--expected-ports",
            ports,
            "--reduce",
            "ticer",
            "--reduce-tau",
            "1e-12",
            "--min-coupling-ff",
            "0.1",
            "--out-spice",
            str(pex_ticer),
            "--json",
        ],
        work_dir,
    )

    pex_top = work_dir / "sar_analog_extracted_top.sp"
    pex_top.write_text(
        "* Post-layout extracted IHP SG13G2 SAR analog macro (RustRCX 2.5D+FVM)\n"
        ".param VDD=1.2 VIN=0.60234375\n"
        ".subckt cap_cmim p n w=1u l=1u\n"
        "C1 p n {1.5e-3 * w * l}\n"
        ".ends cap_cmim\n"
        ".subckt rhigh p n w=0.5u l=1u\n"
        "R1 p n {1360.0 * l / w}\n"
        ".ends rhigh\n"
        "Vdd  vdd  0 DC {VDD}\n"
        "Vss  vss  0 DC 0.0\n"
        "Vin  vin  0 DC {VIN}\n"
        "Vref vref 0 DC {VDD}\n"
        + "".join(
            f"R__d2a_hi_b{k} b{k} vdd 1e9\nR__d2a_lo_b{k} b{k} vss 10\n" for k in range(7, -1, -1)
        )
        + "Vsmp sample_en 0 DC 0.0\n"
        "Vclk cmp_clk   0 DC 0.0\n"
        "Xsar vdd vss cmp_clk comp_out b0 b1 b2 b3 b4 b5 b6 b7 sample_en vin vref sar_analog\n"
        ".end\n",
        encoding="utf-8",
    )

    routed_v = routed_sdf_dir / "flow_out" / "artifacts" / "close_antenna" / "routed.v"
    sdf_path = routed_sdf_dir / "sar_ctrl_routed.sdf"
    lib_path = _ihp_cosim_library(routed_sdf_dir / "flow_out")

    base_cfg = json.loads((sar / "cosim_transistor_ihp.json").read_text(encoding="utf-8"))
    base_cfg["name"] = "bench_b_extracted_pex_routed_sdf_ihp"
    base_cfg["analog"]["netlist"] = os.path.relpath(pex_top, work_dir)
    base_cfg["analog"]["pdk"] = "ihp-sg13g2"
    base_cfg["analog"]["corner"] = "tt"
    base_cfg["analog"]["includes"] = [os.path.relpath(pex_cc, work_dir)]
    base_cfg["analog"]["osdi"] = [
        os.path.relpath(ROOT / ".work" / "osdi" / "psp103.osdi", work_dir),
        os.path.relpath(ROOT / ".work" / "osdi" / "psp103_nqs.osdi", work_dir),
    ]
    base_cfg["digital"]["sources"] = [os.path.relpath(routed_v, work_dir)]
    base_cfg["digital"]["libs"] = [str(lib_path)]
    base_cfg["digital"]["sdf"] = os.path.relpath(sdf_path, work_dir)
    base_cfg["digital"]["sdf_corner"] = "typ"

    cfg_cc = work_dir / "cosim_pex_cc.json"
    cfg_cc.write_text(json.dumps(base_cfg, indent=2), encoding="utf-8")
    sweep_dir = work_dir / "pex_sweep"
    sweep_dir.mkdir(parents=True)

    def _one_pex(idx: int) -> dict:
        vin = (idx + 0.5) * 1.2 / n_samples
        out_d = sweep_dir / f"s_{idx:03d}"
        res, _ = run_json(
            [
                str(ams_bin),
                "--format",
                "json",
                "run",
                str(cfg_cc),
                "--param",
                f"VIN={vin:.9f}",
                "--out",
                str(out_d),
            ],
            work_dir,
        )
        ds = json.loads((out_d / "mixed_dataset.json").read_text(encoding="utf-8"))
        code = int(ds["digital_signals"]["dout"]["transitions"][-1][1], 2)
        return {"idx": idx, "vin_v": vin, "code_meas": code, "stats": res["stats"]}

    t0 = time.perf_counter()
    with ThreadPoolExecutor(max_workers=workers) as ex:
        rows = list(ex.map(_one_pex, range(n_samples)))
    sweep_ms = (time.perf_counter() - t0) * 1e3
    rows.sort(key=lambda r: r["idx"])
    camp.check_sweep_length(rows, n_samples)
    metrics = evaluate_sweep(rows, bits=8, vref=1.2)

    # 5-point TICER-reduced full R+C cross-check across the rail (codes 8, 64, 128, 192, 248).
    ticer_cfg = json.loads(json.dumps(base_cfg))
    ticer_cfg["name"] = "bench_b_extracted_ticer_rcc_ihp"
    ticer_cfg["analog"]["includes"] = [os.path.relpath(pex_ticer, work_dir)]
    cfg_ticer = work_dir / "cosim_pex_ticer.json"
    cfg_ticer.write_text(json.dumps(ticer_cfg, indent=2), encoding="utf-8")
    ticer_codes = [8, 64, 128, 192, 248]

    def _one_ticer(code: int) -> dict:
        vin = (code + 0.5) * 1.2 / 256.0
        out_d = work_dir / f"ticer_{code}"
        res, ms = run_json(
            [
                str(ams_bin),
                "--format",
                "json",
                "run",
                str(cfg_ticer),
                "--param",
                f"VIN={vin:.9f}",
                "--out",
                str(out_d),
            ],
            work_dir,
        )
        ds = json.loads((out_d / "mixed_dataset.json").read_text(encoding="utf-8"))
        got = int(ds["digital_signals"]["dout"]["transitions"][-1][1], 2)
        return {"expected": code, "got": got, "exact": got == code, "ms": round(ms, 1)}

    with ThreadPoolExecutor(max_workers=min(5, workers)) as ex:
        ticer_checks = list(ex.map(_one_ticer, ticer_codes))

    ok = bool(
        st0.get("tier") == "Tier1Contract"
        and refused_proc.returncode == 2
        and prov.get("ok") is True
        and exp.get("status") == "conforming"
        and chk.get("status") == "pass"
        and prom.get("tier") == "Tier3Signoff"
        and prom.get("signoff_eligible") is True
        and prom.get("promotion", {}).get("interface_unchanged") is True
        and prom.get("promotion", {}).get("body_changed") is True
        and signoff.get("ok") is True
        and signoff.get("design_json_edits") == 0
        and signoff.get("pnr_steps_executed") == 0
        and signoff.get("pnr_steps_cached") == 7
        and drc_main_rec.get("evidence", {}).get("metrics", {}).get("total_violations") == 0
        and drc_ant_rec.get("evidence", {}).get("metrics", {}).get("total_violations") == 0
        and latchup_rec.get("evidence", {}).get("metrics", {}).get("total_violations") == 0
        and lvs_rep.get("verdict") == "pass"
        and len(lvs_rep.get("mismatches", [])) == 0
        and metrics["gate_pass"]
        and all(c["exact"] for c in ticer_checks)
    )
    return {
        "initial_tier": st0.get("tier"),
        "virtual_signoff_refused_rc": refused_proc.returncode,
        "provisional_pnr_ms": round(prov_ms, 2),
        "rustlayout_edit_rev": out_edit.get("new_rev"),
        "rustlayout_edit_ms": round(edit_ms, 2),
        "abstract_export_status": exp.get("status"),
        "abstract_export_ms": round(exp_ms, 2),
        "block_drc_violations": chk.get("drc", {}).get("total"),
        "block_lvs_matched": chk.get("lvs", {}).get("matched"),
        "block_lvs_nets": chk.get("lvs", {}).get("nets_layout"),
        "block_check_ms": round(chk_ms, 2),
        "promoted_tier": prom.get("tier"),
        "promote_interface_unchanged": prom.get("promotion", {}).get("interface_unchanged"),
        "promote_body_changed": prom.get("promotion", {}).get("body_changed"),
        "promote_ms": round(prom_ms, 2),
        "signoff_sync_ok": signoff.get("ok"),
        "signoff_design_json_edits": signoff.get("design_json_edits"),
        "signoff_pnr_steps_executed": signoff.get("pnr_steps_executed"),
        "signoff_pnr_steps_cached": signoff.get("pnr_steps_cached"),
        "signoff_total_steps": len(signoff_steps),
        "signoff_sync_ms": round(signoff_ms, 2),
        "fullchip_drc_main_violations": drc_main_rec.get("evidence", {})
        .get("metrics", {})
        .get("total_violations"),
        "fullchip_drc_main_rules": drc_main_rec.get("evidence", {})
        .get("metrics", {})
        .get("rules_evaluated"),
        "fullchip_drc_antenna_violations": drc_ant_rec.get("evidence", {})
        .get("metrics", {})
        .get("total_violations"),
        "fullchip_latchup_violations": latchup_rec.get("evidence", {})
        .get("metrics", {})
        .get("total_violations"),
        "fullchip_lvs_verdict": lvs_rep.get("verdict"),
        "fullchip_lvs_devices_layout": lvs_rep.get("devices_layout"),
        "fullchip_lvs_nets_matched": lvs_rep.get("nets_layout"),
        "fullchip_lvs_mismatches": len(lvs_rep.get("mismatches", [])),
        "pex_cc_summary": {
            "mosfets": rcx_cc["mosfets"],
            "mim_caps": rcx_cc["mim_caps"],
            "resistors_drawn": rcx_cc["resistors_drawn"],
            "rc_capacitors": rcx_cc["rc_capacitors"],
            "total_ground_ff": round(rcx_cc["total_ground_ff"], 2),
            "total_coupling_ff": round(rcx_cc["total_coupling_ff"], 2),
            "extract_ms": round(rcx_cc_ms, 2),
        },
        "pex_ticer_rcc_summary": {
            "rc_nodes": rcx_ticer["rc_nodes"],
            "rc_resistors": rcx_ticer["rc_resistors"],
            "rc_capacitors": rcx_ticer["rc_capacitors"],
            "total_ground_ff": round(rcx_ticer["total_ground_ff"], 2),
            "total_coupling_ff": round(rcx_ticer["total_coupling_ff"], 2),
            "probe_checks": ticer_checks,
        },
        "sweep_elapsed_ms": round(sweep_ms, 2),
        "sample_stats_midpoint": rows[len(rows) // 2]["stats"],
        "metrics": metrics,
        "gate_pass": ok,
    }


def run_g8_three_tool_focus_gate() -> dict:
    """Verify G6/G8: bi-directional rusteda.focus.v1 across RustSchem, RustLayout, RustEDA Studio & Flow Ribbon."""
    apps_dir = ROOT / "apps"
    apps_tgt = ROOT / ".work" / "target" / "RustEDA"
    rs_dir = ROOT / "modules" / "RustSchem"
    rs_tgt = ROOT / ".work" / "target" / "RustSchem"
    rl_dir = ROOT / "modules" / "RustLayout"
    rl_tgt = ROOT / ".work" / "target" / "RustLayout"
    _, studio_ms = _run_cargo_release_test(
        apps_dir,
        apps_tgt,
        ["--no-default-features", "-p", "rusteda-studio", "--", "focus"],
    )
    _, schem_ms = _run_cargo_release_test(
        rs_dir,
        rs_tgt,
        ["-p", "rustschem-app", "--test", "live_flow", "--test", "phase0_elec_rev_focus"],
    )
    _, layout_app_ms = _run_cargo_release_test(
        rl_dir,
        rl_tgt,
        ["-p", "rustlayout-app", "--test", "semantic_focus"],
    )
    _, layout_cli_ms = _run_cargo_release_test(
        rl_dir,
        rl_tgt,
        ["-p", "rustlayout-cli", "--test", "focus"],
    )
    layout_ms = layout_app_ms + layout_cli_ms
    return {
        "studio_focus_ok": True,
        "studio_focus_ms": round(studio_ms, 2),
        "rustschem_live_ribbon_and_focus_ok": True,
        "rustschem_focus_ms": round(schem_ms, 2),
        "rustlayout_semantic_focus_ok": True,
        "rustlayout_focus_ms": round(layout_ms, 2),
        "gate_pass": True,
    }


def run_g8_repo_hygiene() -> dict:
    """Verify G8: ./dev shared, check_repository_boundaries.py, and check_dependency_direction.py."""
    py = sys.executable
    shared, shared_ms = run_json([py, str(ROOT / "dev"), "shared"], ROOT)
    bounds, bounds_ms = run_json([py, str(ROOT / "scripts/check_repository_boundaries.py")], ROOT)
    deps, deps_ms = run_json(
        [py, str(ROOT / "scripts/check_dependency_direction.py"), "--json"], ROOT
    )
    ok = bool(
        shared.get("ok") is True
        and bounds.get("ok") is True
        and len(bounds.get("active_dependencies", [])) == 0
        and deps.get("ok") is True
        and len(deps.get("violations", [])) == 0
    )
    return {
        "shared_ok": shared.get("ok") is True,
        "foundation_revision": shared.get("foundation", {}).get("revision"),
        "shared_ms": round(shared_ms, 2),
        "boundaries_ok": bounds.get("ok") is True,
        "boundaries_files_scanned": bounds.get("files_scanned"),
        "boundaries_active_deps": len(bounds.get("active_dependencies", [])),
        "boundaries_ms": round(bounds_ms, 2),
        "dependency_direction_ok": deps.get("ok") is True,
        "checked_manifests": deps.get("checked_manifests"),
        "dependency_violations": len(deps.get("violations", [])),
        "dependency_direction_ms": round(deps_ms, 2),
        "gate_pass": ok,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Run Phase 9 end-to-end mixed-signal qualification.")
    ap.add_argument("--work-dir", type=pathlib.Path, default=ROOT / ".work/phase9-e2e")
    ap.add_argument("--out", type=pathlib.Path, default=ROOT / ".work/phase9-e2e/receipt.json")
    ap.add_argument("--sar-samples", type=int, default=256)
    ap.add_argument("--workers", type=int, default=8)
    ap.add_argument("--only-routed-sdf", action="store_true")
    args = ap.parse_args()

    rusteda = camp.locate_binary("RustEDA", "rusteda")
    ams_bin = camp.locate_binary("RustEDA", "rusteda-ams")
    rustschem = camp.locate_binary("RustSchem", "rustschem")
    rustlayout = camp.locate_binary("RustLayout", "rustlayout")
    rustrcx = camp.locate_binary("RustRCX", "rustrcx")
    if not rusteda or not ams_bin or not rustschem or not rustlayout or not rustrcx:
        raise RuntimeError(
            "build .work/target/{RustEDA/release/{rusteda,rusteda-ams},RustSchem/release/rustschem,RustLayout/release/rustlayout,RustRCX/release/rustrcx} first"
        )

    args.work_dir = args.work_dir.resolve()
    args.out = args.out.resolve()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    metadata = camp.campaign_metadata()
    if args.only_routed_sdf:
        res = run_routed_gate_sdf_cosim(
            rusteda, ams_bin, args.work_dir / "routed_sdf", args.sar_samples, args.workers
        )
        print(json.dumps({**metadata, **res}, indent=2))
        return 0 if res["gate_pass"] else 1

    receipt: dict = {
        "schema": "rusteda.v1",
        "campaign": "mixed_signal_phase9_e2e",
        **metadata,
        "gates": {},
    }
    receipt["gates"]["G1_rustschem_rtl_va_partition"] = run_g1_rustschem_import_and_partition(
        rustschem, args.work_dir / "g1_rustschem"
    )
    receipt["gates"]["G1_rustschem_corpus_bus_v1"] = run_g1_rustschem_corpus_bus_v1_gates()
    receipt["gates"]["G2_sessions_vcd_and_osdi_rollback"] = (
        run_g2_session_parity_and_osdi_rollback()
    )
    receipt["gates"]["G2_ams_overhead_and_scale"] = run_g2_ams_overhead_and_scale_gates()
    receipt["gates"]["G2_three_pdk_virtual_sar"] = run_g2_three_pdk_virtual_sar(
        rusteda, args.work_dir / "g2_3pdk"
    )
    receipt["gates"]["G4_macro_abstract_and_sync"] = run_g4_macro_abstract_and_sync_gate()
    receipt["gates"]["G3_rustschem_mixed_plot_measure"] = run_g3_rustschem_mixed_plot_and_measure(
        rustschem, args.work_dir / "g3_mixed_plot"
    )
    receipt["gates"]["G3_bench_a_rc_schmitt"] = camp.run_bench_a(ams_bin, args.work_dir / "bench_a")
    receipt["gates"]["G3_bench_b_functional"] = camp.run_sar_sweep(
        ams_bin,
        BENCH_DIR / "bench_b_sar_adc" / "cosim_functional.json",
        args.work_dir / "bench_b_func",
        n_samples=args.sar_samples,
        workers=args.workers,
    )
    receipt["gates"]["G3_bench_b_transistor_ihp"] = camp.run_sar_sweep(
        ams_bin,
        BENCH_DIR / "bench_b_sar_adc" / "cosim_transistor_ihp.json",
        args.work_dir / "bench_b_tran",
        n_samples=args.sar_samples,
        workers=args.workers,
    )
    receipt["gates"]["G3_bench_b_routed_gate_sdf_ihp"] = run_routed_gate_sdf_cosim(
        rusteda, ams_bin, args.work_dir / "routed_sdf", args.sar_samples, args.workers
    )
    receipt["gates"]["G5_rustlayout_pcell_eco_bench_b"] = run_g5_rustlayout_pcell_eco_and_bench_b()
    receipt["gates"]["G6_G7_signoff_and_extracted_pex_ihp"] = (
        run_g6_g7_signoff_and_extracted_pex_cosim(
            rusteda,
            rustlayout,
            rustrcx,
            ams_bin,
            args.work_dir / "g6_g7_signoff",
            args.work_dir / "routed_sdf",
            args.sar_samples,
            args.workers,
        )
    )
    receipt["gates"]["G3_bench_c_ldo"] = camp.run_bench_c(ams_bin, args.work_dir / "bench_c")
    receipt["gates"]["G7_bench_c_ldo_routed_gate_sdf_ihp"] = run_bench_c_routed_gate_sdf(
        rusteda, ams_bin, rustschem, args.work_dir / "bench_c_routed_sdf"
    )
    receipt["gates"]["G7_rustroad_multidomain_pdn"] = run_g7_rustroad_multidomain_pdn_gate()
    receipt["gates"]["G8_bench_d_bidir"] = camp.run_bench_d(ams_bin, args.work_dir / "bench_d")
    receipt["gates"]["G8_three_pdk_transistor_cosim"] = run_g8_three_pdk_transistor_cosim_parity(
        ams_bin, args.work_dir / "g8_3pdk_cosim", args.sar_samples, args.workers
    )
    receipt["gates"]["G8_three_tool_focus"] = run_g8_three_tool_focus_gate()
    receipt["gates"]["G8_repo_hygiene"] = run_g8_repo_hygiene()

    def _view_row(label: str, entry: dict) -> dict:
        m = entry["metrics"]
        st = entry.get("sample_stats_midpoint", {})
        return {
            "view": label,
            "codes_hit": m["codes_hit"],
            "codes_total": m["codes_total"],
            "missing_code_count": m["missing_code_count"],
            "measurement_scope": m["measurement_scope"],
            "monotonic": m["monotonic"],
            "max_code_error": m["max_code_error"],
            "max_abs_dnl_lsb": m["max_abs_dnl_lsb"],
            "max_abs_inl_lsb": m["max_abs_inl_lsb"],
            "elapsed_ms": entry.get("elapsed_ms") or entry.get("sweep_elapsed_ms"),
            "midpoint_analog_steps": st.get("accepted_steps"),
            "midpoint_digital_events": st.get("digital_events"),
            "midpoint_lu_factorizations": st.get("lu_factorizations"),
            "gate_pass": m["gate_pass"],
        }

    receipt["sar_view_comparison"] = [
        _view_row("functional_va_rtl", receipt["gates"]["G3_bench_b_functional"]),
        _view_row("transistor_psp103_rtl", receipt["gates"]["G3_bench_b_transistor_ihp"]),
        _view_row("timed_psp103_routed_sdf", receipt["gates"]["G3_bench_b_routed_gate_sdf_ihp"]),
        _view_row(
            "extracted_pex_routed_sdf",
            receipt["gates"]["G6_G7_signoff_and_extracted_pex_ihp"],
        ),
    ]

    receipt["ok"] = all(
        [
            receipt["gates"]["G1_rustschem_rtl_va_partition"]["gate_pass"],
            receipt["gates"]["G1_rustschem_corpus_bus_v1"]["gate_pass"],
            receipt["gates"]["G2_sessions_vcd_and_osdi_rollback"]["gate_pass"],
            receipt["gates"]["G2_ams_overhead_and_scale"]["gate_pass"],
            receipt["gates"]["G2_three_pdk_virtual_sar"]["gate_pass"],
            receipt["gates"]["G4_macro_abstract_and_sync"]["gate_pass"],
            receipt["gates"]["G3_rustschem_mixed_plot_measure"]["gate_pass"],
            receipt["gates"]["G3_bench_a_rc_schmitt"]["gate_pass"],
            receipt["gates"]["G3_bench_b_functional"]["metrics"]["gate_pass"],
            receipt["gates"]["G3_bench_b_transistor_ihp"]["metrics"]["gate_pass"],
            receipt["gates"]["G3_bench_b_routed_gate_sdf_ihp"]["gate_pass"],
            receipt["gates"]["G5_rustlayout_pcell_eco_bench_b"]["gate_pass"],
            receipt["gates"]["G6_G7_signoff_and_extracted_pex_ihp"]["gate_pass"],
            receipt["gates"]["G3_bench_c_ldo"]["gate_pass"],
            receipt["gates"]["G7_bench_c_ldo_routed_gate_sdf_ihp"]["gate_pass"],
            receipt["gates"]["G7_rustroad_multidomain_pdn"]["gate_pass"],
            receipt["gates"]["G8_bench_d_bidir"]["gate_pass"],
            receipt["gates"]["G8_three_pdk_transistor_cosim"]["gate_pass"],
            receipt["gates"]["G8_three_tool_focus"]["gate_pass"],
            receipt["gates"]["G8_repo_hygiene"]["gate_pass"],
        ]
    )

    text = json.dumps(receipt, indent=2, sort_keys=True)
    if "/Users/" in text or "/home/" in text:
        raise RuntimeError("refusing to write receipt containing local machine path")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if receipt["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
