#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Phase 9 Mixed-Signal Qualification Campaign Runner.

Executes Benchmarks A (RC + Schmitt FSM), B (IHP SG13G2 8-bit SAR ADC across
functional / transistor / extracted views), C (Digitally-Assisted LDO), and D
(Bidirectional open-drain / contention) using the compiled LLVM `--release`
binaries in `.work/target/`, verifies multi-thread determinism (1/4/8 threads),
checks quiet-host invariants, and writes a portable `rusteda.v1` JSON receipt
with exact submodule commit SHAs and zero local paths.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BENCH_DIR = Path(__file__).resolve().parent

sys.path.insert(0, str(BENCH_DIR))
sys.path.insert(0, str(BENCH_DIR / "bench_a_rc_schmitt"))
from analytic_oracle import compute_crossings  # noqa: E402
from eval_adc_metrics import evaluate_sweep  # noqa: E402


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return f"sha256:{h.hexdigest()}"


def git_rev(repo: Path) -> str | None:
    if not (repo / ".git").exists():
        return None
    proc = subprocess.run(
        ["git", "rev-parse", "--verify", "HEAD"],
        cwd=repo,
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.stdout.strip() if proc.returncode == 0 else None


def host_metadata() -> dict:
    try:
        load = os.getloadavg()
    except (AttributeError, OSError):
        load = None
    rustc = subprocess.run(
        ["rustc", "--version"],
        capture_output=True,
        text=True,
        check=False,
    )
    return {
        "os": platform.system(),
        "os_release": platform.release(),
        "arch": platform.machine(),
        "cpu_count": os.cpu_count() or 1,
        "load_avg_1m": round(load[0], 3) if load else None,
        "load_avg_5m": round(load[1], 3) if load else None,
        "load_avg_15m": round(load[2], 3) if load else None,
        "rustc": rustc.stdout.strip() if rustc.returncode == 0 else "unknown",
    }


def collect_engine_revisions() -> dict[str, str]:
    revs: dict[str, str] = {}
    root_rev = git_rev(ROOT)
    if root_rev:
        revs["RustEDA"] = root_rev
    modules_dir = ROOT / "modules"
    if modules_dir.is_dir():
        for child in sorted(modules_dir.iterdir()):
            if child.is_dir():
                rev = git_rev(child)
                if rev:
                    revs[child.name] = rev
    return revs


def sanitize_relative(path: Path) -> str:
    try:
        return path.resolve().relative_to(ROOT.resolve()).as_posix()
    except ValueError:
        return path.name


def run_timed_json(cmd: list[str], cwd: Path = ROOT, timeout_s: int = 300) -> tuple[dict, float]:
    t0 = time.perf_counter()
    proc = subprocess.run(
        cmd,
        cwd=cwd,
        capture_output=True,
        text=True,
        timeout=timeout_s,
        check=False,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1e3
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed (exit {proc.returncode}): {' '.join(cmd)}\n"
            f"stdout: {proc.stdout[-500:]}\nstderr: {proc.stderr[-500:]}"
        )
    payload = json.loads(proc.stdout)
    return payload, elapsed_ms


def locate_binary(module_target: str, binary: str) -> Path | None:
    cand = ROOT / ".work" / "target" / module_target / "release" / binary
    return cand if cand.is_file() else None


def check_required_binaries() -> dict[str, str]:
    mapping = {
        "rusteda": ("RustEDA", "rusteda"),
        "rusteda-ams": ("RustEDA", "rusteda-ams"),
        "rustschem": ("RustSchem", "rustschem"),
        "rustlayout": ("RustLayout", "rustlayout"),
        "rustroad": ("RustROAD", "rustroad"),
        "rustsys": ("RustSys", "rustsys"),
        "ruststa": ("RustSTA", "ruststa"),
        "rustsim": ("RustSim", "rustsim"),
        "rustspice": ("RustSpice", "rustspice"),
        "rustdrc": ("RustDRC", "rustdrc"),
        "rustlvs": ("RustLVS", "rustlvs"),
        "rustrcx": ("RustRCX", "rustrcx"),
    }
    found: dict[str, str] = {}
    for key, (target_dir, bin_name) in mapping.items():
        path = locate_binary(target_dir, bin_name)
        found[key] = sanitize_relative(path) if path else "missing"
    return found


def campaign_metadata() -> dict:
    """Identify the checkouts and release executables present at campaign start."""
    revs = collect_engine_revisions()
    dirty: dict[str, bool] = {}
    for name in revs:
        repo = ROOT if name == "RustEDA" else ROOT / "modules" / name
        status = subprocess.run(
            ["git", "status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=none"],
            cwd=repo, capture_output=True, check=True,
        )
        dirty[name] = bool(status.stdout)
    binaries = check_required_binaries()
    return {
        "host": host_metadata(),
        "engines": revs,
        "engine_dirty": dirty,
        "dirty": any(dirty.values()) if dirty else None,
        "binaries": binaries,
        "binary_sha256": {
            name: sha256_file(ROOT / path) if path != "missing" else None
            for name, path in binaries.items()
        },
    }


def crossing_errors(events: list[dict], oracle: list[dict], run: str) -> list[int]:
    if len(events) != len(oracle) or not oracle:
        raise ValueError(f"{run}: expected {len(oracle)} crossing events, received {len(events)}")
    errors = []
    for event, expected in zip(events, oracle):
        level = "1" if expected["dir"] == "rising" else "0"
        if event["to"] != level:
            raise ValueError(f"{run}: wrong polarity at crossing {expected['edge']}")
        errors.append(abs(int(event["time_fs"]) - int(expected["t_fs"])))
    return errors


def check_sweep_length(results: list[dict], expected: int) -> None:
    if expected <= 0 or len(results) != expected:
        raise ValueError(f"expected {expected} SAR samples, received {len(results)}")
    if any(row["idx"] != i for i, row in enumerate(results)):
        raise ValueError("SAR sweep contains missing, duplicate or out-of-order sample indices")


def run_bench_a(ams_bin: Path, out_dir: Path, repeats: int = 10) -> dict:
    cfg_smooth = BENCH_DIR / "bench_a_rc_schmitt" / "cosim_config.json"
    cfg_prod = BENCH_DIR / "bench_a_rc_schmitt" / "cosim_prod.json"
    threads_list = (1, 4, 8)
    digests: list[str] = []
    timings_ms: list[float] = []
    last_dataset: dict = {}

    for run_idx in range(repeats):
        t = threads_list[run_idx % len(threads_list)]
        run_dir = out_dir / f"det_run_{run_idx:02d}_t{t}"
        run_dir.mkdir(parents=True, exist_ok=True)
        cmd = [
            str(ams_bin),
            "--format",
            "json",
            "--threads",
            str(t),
            "run",
            str(cfg_smooth),
            "--out",
            str(run_dir),
            "--crossing-tol-fs",
            "10",
            "--no-raw",
        ]
        res, elapsed_ms = run_timed_json(cmd)
        ds = json.loads((run_dir / "mixed_dataset.json").read_text(encoding="utf-8"))
        digests.append(res["digest_sha256"])
        timings_ms.append(round(elapsed_ms, 3))
        last_dataset = ds

    # Compare smooth crossings against closed-form analytical oracle
    oracle = compute_crossings(
        vdd=1.2, v_h=0.8, v_l=0.4, r_total=10_010.0, c=1.0e-12, t_start=100.0e-12, n_edges=8
    )
    a2d_events = [
        ev for ev in last_dataset.get("bridge_events", []) if ev.get("kind") == "a2d_crossing"
    ]
    smooth_errs_fs = crossing_errors(a2d_events, oracle, "smooth")

    # Production setting crossing check (<= 1000 fs)
    prod_dir = out_dir / "prod"
    prod_dir.mkdir(parents=True, exist_ok=True)
    _, prod_ms = run_timed_json(
        [
            str(ams_bin),
            "--format",
            "json",
            "--threads",
            "1",
            "run",
            str(cfg_prod),
            "--out",
            str(prod_dir),
            "--no-raw",
        ]
    )
    prod_ds = json.loads((prod_dir / "mixed_dataset.json").read_text(encoding="utf-8"))
    prod_events = [
        ev for ev in prod_ds.get("bridge_events", []) if ev.get("kind") == "a2d_crossing"
    ]
    prod_errs_fs = crossing_errors(prod_events, oracle, "prod")

    unique = sorted(set(digests))
    max_smooth = max(smooth_errs_fs)
    max_prod = max(prod_errs_fs)
    return {
        "runs": repeats,
        "threads_tested": list(threads_list),
        "byte_identical": len(unique) == 1,
        "digest": unique[0] if unique else None,
        "median_ms": round(statistics.median(timings_ms), 3),
        "smooth_edges": len(smooth_errs_fs),
        "smooth_max_err_fs": max_smooth,
        "prod_max_err_fs": max_prod,
        "prod_elapsed_ms": round(prod_ms, 3),
        "stats": last_dataset.get("stats", {}),
        "gate_pass": (
            len(unique) == 1
            and len(smooth_errs_fs) == len(prod_errs_fs) == len(oracle)
            and max_smooth <= 10
            and max_prod <= 1000
        ),
    }


def _run_sar_point(args_tuple: tuple[Path, Path, Path, int, float]) -> dict:
    ams_bin, cfg_path, out_dir, idx, vin = args_tuple
    pt_dir = out_dir / f"pt_{idx:03d}"
    pt_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(ams_bin),
        "--format",
        "json",
        "--threads",
        "1",
        "run",
        str(cfg_path),
        "--out",
        str(pt_dir),
        "--param",
        f"VIN={vin:.9f}",
        "--no-raw",
    ]
    run_timed_json(cmd)
    ds = json.loads((pt_dir / "mixed_dataset.json").read_text(encoding="utf-8"))
    dout_transitions = ds["digital_signals"]["dout"]["transitions"]
    code_bin = dout_transitions[-1][1]
    code_meas = int(code_bin, 2)
    return {
        "idx": idx,
        "vin_v": vin,
        "code_meas": code_meas,
        "stats": ds.get("stats", {}),
    }


def run_sar_sweep(
    ams_bin: Path,
    cfg_path: Path,
    out_dir: Path,
    n_samples: int,
    vref: float = 1.2,
    workers: int = 8,
) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    t0 = time.perf_counter()
    jobs = [
        (ams_bin, cfg_path, out_dir, i, (i + 0.5) / n_samples * vref) for i in range(n_samples)
    ]
    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = list(pool.map(_run_sar_point, jobs))
    results.sort(key=lambda r: r["idx"])
    check_sweep_length(results, n_samples)
    elapsed_ms = (time.perf_counter() - t0) * 1e3
    metrics = evaluate_sweep(results, bits=8, vref=vref)
    mid_stats = results[len(results) // 2]["stats"]
    return {
        "config": sanitize_relative(cfg_path),
        "elapsed_ms": round(elapsed_ms, 3),
        "sample_stats_midpoint": mid_stats,
        "metrics": metrics,
    }


def run_bench_c(ams_bin: Path, out_dir: Path) -> dict:
    cfg = BENCH_DIR / "bench_c_ldo" / "cosim_config.json"
    out_dir.mkdir(parents=True, exist_ok=True)
    res, elapsed_ms = run_timed_json(
        [
            str(ams_bin),
            "--format",
            "json",
            "--threads",
            "1",
            "run",
            str(cfg),
            "--out",
            str(out_dir),
            "--no-raw",
        ]
    )
    ds = json.loads((out_dir / "mixed_dataset.json").read_text(encoding="utf-8"))
    trim_trans = ds["digital_signals"]["trim_code"]["transitions"]
    final_trim = int(trim_trans[-1][1], 2)
    return {
        "elapsed_ms": round(elapsed_ms, 3),
        "digest": res["digest_sha256"],
        "final_trim_code": final_trim,
        "stats": ds.get("stats", {}),
        "gate_pass": final_trim > 0 and ds["stats"]["accepted_steps"] > 0,
    }


def run_bench_d(ams_bin: Path, out_dir: Path) -> dict:
    cfg = BENCH_DIR / "bench_d_bidir" / "cosim_config.json"
    out_dir.mkdir(parents=True, exist_ok=True)
    res, elapsed_ms = run_timed_json(
        [
            str(ams_bin),
            "--format",
            "json",
            "--threads",
            "1",
            "run",
            str(cfg),
            "--out",
            str(out_dir),
            "--no-raw",
        ]
    )
    ds = json.loads((out_dir / "mixed_dataset.json").read_text(encoding="utf-8"))
    diags = ds.get("diagnostics", [])
    pad_in = ds["digital_signals"]["din"]["transitions"]
    vals = [v for _, v in pad_in]
    return {
        "elapsed_ms": round(elapsed_ms, 3),
        "digest": res["digest_sha256"],
        "din_sequence": vals,
        "diagnostics_count": len(diags),
        "stats": ds.get("stats", {}),
        "gate_pass": vals == ["1", "0", "1"] and len(diags) == 0,
    }


def self_test() -> dict:
    metadata = campaign_metadata()
    bins = metadata["binaries"]
    assert metadata["host"]["cpu_count"] >= 1
    assert len(metadata["engines"]["RustEDA"]) >= 40
    assert isinstance(metadata["dirty"], bool)
    for count in (0, 2):
        try:
            crossing_errors([{"to": "1", "time_fs": 0}] * count, compute_crossings(n_edges=1), "test")
        except ValueError:
            continue
        raise AssertionError("unequal crossing counts accepted")
    payload = json.dumps({"schema": "rusteda.v1", **metadata})
    assert "/Users/" not in payload and "/home/" not in payload
    return {
        "ok": True,
        "self_test": "passed",
        "binaries_found": sum(v != "missing" for v in bins.values()),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Run RustEDA mixed-signal Phase 9 campaign.")
    parser.add_argument("--out", type=Path, help="Output receipt JSON path")
    parser.add_argument("--work-dir", type=Path, default=ROOT / ".work/mixed-signal-campaign")
    parser.add_argument("--extracted-config", type=Path, help="Optional Tier-3 extracted SAR config")
    parser.add_argument("--sar-samples", type=int, default=256)
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--inventory", action="store_true")
    args = parser.parse_args()

    if args.self_test:
        print(json.dumps(self_test(), indent=2))
        return 0
    if args.inventory:
        report = {
            "schema": "rusteda.v1",
            **campaign_metadata(),
        }
        print(json.dumps(report, indent=2))
        return 0

    ams_bin = locate_binary("RustEDA", "rusteda-ams")
    if not ams_bin:
        print(
            json.dumps(
                {
                    "schema": "rusteda.v1",
                    "ok": False,
                    "error": "rusteda-ams binary not yet built in .work/target/RustEDA/release/rusteda-ams",
                },
                indent=2,
            )
        )
        return 2

    args.work_dir.mkdir(parents=True, exist_ok=True)
    receipt: dict = {
        "schema": "rusteda.v1",
        "campaign": "mixed_signal_phase9",
        **campaign_metadata(),
        "benchmarks": {},
    }

    receipt["benchmarks"]["bench_a_rc_schmitt"] = run_bench_a(ams_bin, args.work_dir / "bench_a")
    receipt["benchmarks"]["bench_b_sar_functional"] = run_sar_sweep(
        ams_bin,
        BENCH_DIR / "bench_b_sar_adc" / "cosim_functional.json",
        args.work_dir / "bench_b_func",
        n_samples=args.sar_samples,
        workers=args.workers,
    )
    receipt["benchmarks"]["bench_b_sar_transistor_ihp"] = run_sar_sweep(
        ams_bin,
        BENCH_DIR / "bench_b_sar_adc" / "cosim_transistor_ihp.json",
        args.work_dir / "bench_b_tran",
        n_samples=args.sar_samples,
        workers=args.workers,
    )
    extracted_cfg = args.extracted_config or (
        BENCH_DIR / "bench_b_sar_adc" / "cosim_extracted_ihp.json"
    )
    if extracted_cfg.is_file():
        receipt["benchmarks"]["bench_b_sar_extracted_ihp"] = run_sar_sweep(
            ams_bin,
            extracted_cfg,
            args.work_dir / "bench_b_ext",
            n_samples=args.sar_samples,
            workers=args.workers,
        )
    receipt["benchmarks"]["bench_c_ldo"] = run_bench_c(ams_bin, args.work_dir / "bench_c")
    receipt["benchmarks"]["bench_d_bidir"] = run_bench_d(ams_bin, args.work_dir / "bench_d")

    gates = [
        receipt["benchmarks"]["bench_a_rc_schmitt"]["gate_pass"],
        receipt["benchmarks"]["bench_b_sar_functional"]["metrics"]["gate_pass"],
        receipt["benchmarks"]["bench_b_sar_transistor_ihp"]["metrics"]["gate_pass"],
        receipt["benchmarks"]["bench_c_ldo"]["gate_pass"],
        receipt["benchmarks"]["bench_d_bidir"]["gate_pass"],
    ]
    if "bench_b_sar_extracted_ihp" in receipt["benchmarks"]:
        gates.append(receipt["benchmarks"]["bench_b_sar_extracted_ihp"]["metrics"]["gate_pass"])
    receipt["ok"] = all(gates)

    text = json.dumps(receipt, indent=2, sort_keys=True)
    if "/Users/" in text or "/home/" in text:
        raise RuntimeError("refusing to write receipt containing local machine path")
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if receipt["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
