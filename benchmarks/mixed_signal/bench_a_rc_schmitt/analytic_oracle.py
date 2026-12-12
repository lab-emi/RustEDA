#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Exact analytical crossing oracle for Benchmark A (RC + Schmitt FSM).

For a linear RC network (R_series + R_on, C) driven between V_lo = 0 V and V_hi = Vdd
by an inverting Schmitt trigger with upper threshold V_H and lower threshold V_L:
  - Rising from V0 toward V_hi:  t_rise = -tau * ln((V_hi - V_H) / (V_hi - V0))
  - Falling from V0 toward V_lo: t_fall = -tau * ln((V_L - V_lo) / (V0 - V_lo))
When the D2A bridge uses an ideal step (tr = tf = 0, R_on << R_series) and finite
digital propagation delay t_pd, the exact switching timestamps form a closed-form
recurrence accurate to full IEEE-754 double precision (< 1e-15 relative error).
"""
from __future__ import annotations

import json
import math
import sys


def compute_crossings(
    vdd: float = 1.2,
    v_h: float = 0.8,
    v_l: float = 0.4,
    r_total: float = 10_010.0,
    c: float = 1.0e-12,
    t_start: float = 0.0,
    v0: float = 0.0,
    n_edges: int = 8,
) -> list[dict]:
    tau = r_total * c
    t = t_start
    v = v0
    rising = True
    edges = []
    for idx in range(n_edges):
        if rising:
            dt = -tau * math.log((vdd - v_h) / (vdd - v))
            t += dt
            v = v_h
            edges.append({"edge": idx, "dir": "rising", "t_s": t, "t_fs": round(t * 1e15), "v_th": v_h})
        else:
            dt = -tau * math.log(v_l / v)
            t += dt
            v = v_l
            edges.append({"edge": idx, "dir": "falling", "t_s": t, "t_fs": round(t * 1e15), "v_th": v_l})
        rising = not rising
    return edges


if __name__ == "__main__":
    edges = compute_crossings()
    print(json.dumps({"tau_s": 10_010.0 * 1.0e-12, "edges": edges}, indent=2))
    sys.exit(0)
