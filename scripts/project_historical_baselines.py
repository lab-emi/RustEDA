#!/usr/bin/env python3
"""Reproduce the historical measurements from pinned Git blobs without checking them out."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys

if __package__:
    from . import plan_tracker as tracker
else:
    import plan_tracker as tracker


def paired_qor(receipt: dict) -> dict:
    metrics = ("standard_cell_area_um2", "modeled_power_mw", "setup_fmax_mhz")
    return {"scope": receipt["scope"], "pairs": {
        pdk: {"source_run_ids": pair["source_run_ids"],
              "flows": {name: {key: flow[key] for key in metrics}
                        for name, flow in pair["flows"].items()}}
        for pdk, pair in receipt["pairs"].items()
    }}


EXTRACT = {
    "ihp": tracker.ihp_baseline,
    "sky130": tracker.sky130_baseline,
    "paired_qor": paired_qor,
    "tight_clock": tracker.tight_clock_baseline,
    "multi_design": tracker.multi_design_baseline,
}


def project(name: str, data: bytes, locked: dict) -> bytes:
    relative, pinned, schema = (tracker.BASELINE_RECEIPTS | tracker.SUPPLEMENTAL_RECEIPTS)[name]
    path = f"docs/benchmarks/{relative}"
    digest = {"sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data)}
    if digest["sha256"] != pinned or (name in tracker.BASELINE_RECEIPTS and digest != locked[path]):
        raise ValueError(f"{path}: SHA-256 or size mismatch for historical original")
    raw = tracker.json_object(data)
    if raw["schema"] != schema:
        raise ValueError(f"{path}: expected {schema}")
    facts = EXTRACT[name](raw) if name in EXTRACT else tracker.gf180_baseline({name: raw})
    record = {
        "schema": tracker.PROJECTION_SCHEMA,
        "original": {"commit": tracker.HISTORICAL_COMMIT, "path": path, "schema": schema, **digest},
        "measurements": facts,
        "live_comparison": "unverified",
    }
    text = json.dumps(record, sort_keys=True, indent=2, allow_nan=False) + "\n"
    if re.search(r'/(?:Users|home|tmp|private|var|mnt|opt|work|root)/|[A-Za-z]:\\\\|~/|\.work/', text):
        raise ValueError(f"{path}: projection contains a local path")
    return text.encode()


def reproduce(check: bool) -> None:
    root = tracker.ROOT
    campaign = tracker.json_object(tracker.read_bytes(root / "docs/benchmarks/phase10-pure-rust-campaign.json"))
    locked = campaign["librelane_openroad_live_comparison"]["locked_baseline_receipts"]
    if set(locked) != {f"docs/benchmarks/{row[0]}" for row in tracker.BASELINE_RECEIPTS.values()}:
        raise ValueError("the campaign and historical receipt set disagree")
    for name, (relative, _, _) in (tracker.BASELINE_RECEIPTS | tracker.SUPPLEMENTAL_RECEIPTS).items():
        source = f"{tracker.HISTORICAL_COMMIT}:docs/benchmarks/{relative}"
        data = subprocess.check_output(["git", "cat-file", "blob", source], cwd=root)
        projected = project(name, data, locked)
        digest = hashlib.sha256(projected).hexdigest()
        path = root / tracker.PROJECTION_DIR / f"{name}.json"
        if check:
            if tracker.read_bytes(path) != projected:
                raise ValueError(f"{name}: checked-in projection differs from the original extraction")
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(projected)
        print(f"{name} {digest}")
    tracker.load_baselines(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare without rewriting projections")
    try:
        reproduce(parser.parse_args().check)
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"historical baselines: {error}")
