#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Compute exact N-bit ADC linearity metrics (missing codes, DNL, INL, offset, gain)
from ramp/code-sweep co-simulation receipts and compare functional/transistor/extracted views.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def evaluate_histogram(counts: list[int], bits: int = 8) -> dict:
    """Compute DNL/INL from a uniform-ramp code-bin histogram (length 2^bits)."""
    n_codes = 1 << bits
    if len(counts) != n_codes:
        raise ValueError(f"expected {n_codes} bins for {bits}-bit ADC, got {len(counts)}")
    interior = counts[1:-1]
    mean_lsb = sum(interior) / len(interior) if interior else 0.0
    if mean_lsb <= 0.0:
        raise ValueError("histogram has zero interior hits")
    dnl = [0.0] * n_codes
    inl = [0.0] * n_codes
    missing = []
    acc = 0.0
    for code in range(n_codes):
        if counts[code] == 0:
            missing.append(code)
        if 0 < code < n_codes - 1:
            d = counts[code] / mean_lsb - 1.0
            dnl[code] = d
            acc += d
            inl[code] = acc
    return {
        "bits": bits,
        "codes_total": n_codes,
        "codes_hit": n_codes - len(missing),
        "missing_codes": missing,
        "missing_code_count": len(missing),
        "dnl_min_lsb": min(dnl[1:-1]),
        "dnl_max_lsb": max(dnl[1:-1]),
        "max_abs_dnl_lsb": max(abs(x) for x in dnl[1:-1]),
        "inl_min_lsb": min(inl[1:-1]),
        "inl_max_lsb": max(inl[1:-1]),
        "max_abs_inl_lsb": max(abs(x) for x in inl[1:-1]),
    }


def evaluate_sweep(samples: list[dict], bits: int = 8, vref: float = 1.2) -> dict:
    """Evaluate ordered ramp/midpoint sweep samples `[{'vin_v': f, 'code_meas': i}, ...]`."""
    n_codes = 1 << bits
    lsb = vref / n_codes
    counts = [0] * n_codes
    code_errors = []
    for row in samples:
        meas = int(row["code_meas"])
        if not (0 <= meas < n_codes):
            raise ValueError(f"measured code {meas} out of [0, {n_codes - 1}]")
        counts[meas] += 1
        ideal = min(n_codes - 1, max(0, int(float(row["vin_v"]) / lsb)))
        code_errors.append(meas - ideal)

    hist_metrics = evaluate_histogram(counts, bits=bits)
    max_code_err = max(abs(e) for e in code_errors) if code_errors else 0
    mean_offset_lsb = sum(code_errors) / len(code_errors) if code_errors else 0.0
    return {
        **hist_metrics,
        "sample_count": len(samples),
        "vref_v": vref,
        "lsb_mv": lsb * 1e3,
        "max_abs_code_error_lsb": max_code_err,
        "mean_offset_lsb": mean_offset_lsb,
        "gate_pass": (
            hist_metrics["missing_code_count"] == 0
            and hist_metrics["max_abs_dnl_lsb"] < 1.0
            and hist_metrics["max_abs_inl_lsb"] < 1.5
        ),
    }


def self_test() -> None:
    # 1. Ideal 8-bit 4x oversampled uniform ramp: 0 missing, DNL=0, INL=0
    samples = [
        {"vin_v": (i + 0.5) / 1024.0 * 1.2, "code_meas": i // 4}
        for i in range(1024)
    ]
    ideal = evaluate_sweep(samples, bits=8, vref=1.2)
    assert ideal["missing_code_count"] == 0
    assert ideal["codes_hit"] == 256
    assert ideal["max_abs_dnl_lsb"] == 0.0
    assert ideal["max_abs_inl_lsb"] == 0.0
    assert ideal["gate_pass"] is True

    # 2. Fault injection: missing code 128 must fail gate_pass
    faulty = [
        {"vin_v": s["vin_v"], "code_meas": 129 if s["code_meas"] == 128 else s["code_meas"]}
        for s in samples
    ]
    bad = evaluate_sweep(faulty, bits=8, vref=1.2)
    assert bad["missing_codes"] == [128]
    assert bad["max_abs_dnl_lsb"] >= 1.0
    assert bad["gate_pass"] is False

    # 3. Realistic 0.25-LSB differential nonlinearity passes gate cleanly
    counts = [4] * 256
    counts[64] = 5
    counts[65] = 3
    mild = evaluate_histogram(counts, bits=8)
    assert mild["missing_code_count"] == 0
    assert abs(mild["max_abs_dnl_lsb"] - 0.25) < 1e-12
    assert abs(mild["max_abs_inl_lsb"] - 0.25) < 1e-12


def main() -> int:
    parser = argparse.ArgumentParser(description="Evaluate N-bit SAR ADC linearity metrics.")
    parser.add_argument("--input", type=Path, help="Input JSON sweep file")
    parser.add_argument("--bits", type=int, default=8)
    parser.add_argument("--vref", type=float, default=1.2)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        print(json.dumps({"ok": True, "self_test": "passed"}))
        return 0
    if not args.input:
        parser.error("--input or --self-test is required")
    data = json.loads(args.input.read_text(encoding="utf-8"))
    samples = data["samples"] if isinstance(data, dict) else data
    report = evaluate_sweep(samples, bits=args.bits, vref=args.vref)
    print(json.dumps(report, indent=2))
    return 0 if report["gate_pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
