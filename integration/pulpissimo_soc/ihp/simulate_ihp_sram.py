#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Simulate the IHP tc_sram adapter against the official macro behavioral model.

The synthesis wrapper declares the macro as a blackbox. For this smoke test the
blackbox declaration is removed and the official `-DFUNCTIONAL` Verilog model is
compiled instead. The built-in test exercises all 16 banks and byte masks.
Its scope is limited to the adapter.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess


SUCCESS = "PASS tc_sram banks=16 masks=16 disabled_write=1"
DEFAULT_TB = Path(__file__).resolve().parent / "sim" / "tb.v"


def passed(code: int, output: str, builtin: bool) -> bool:
    if code or re.search(r"(?i)\b(?:error|fatal|fail(?:ed|ure)?)\b", output):
        return False
    if builtin:
        return output.splitlines().count(SUCCESS) == 1
    return any(re.fullmatch(r"PASS(?:\s.*)?", line) for line in output.splitlines())


def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wrapper", type=Path, required=True)
    parser.add_argument("--ihp-verilog", type=Path, required=True, help="sg13g2_sram/verilog directory")
    parser.add_argument("--workdir", type=Path, required=True)
    parser.add_argument("--tb", type=Path, default=DEFAULT_TB)
    parser.add_argument("--verilator", default="verilator")
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()

    # The compiler runs from the scratch directory. Resolve inputs before
    # changing directories, including the relative paths in the README.
    args.workdir = args.workdir.resolve()
    args.ihp_verilog = args.ihp_verilog.resolve()
    if "/" in args.verilator:
        args.verilator = str(Path(args.verilator).resolve())
    builtin = args.tb.resolve() == DEFAULT_TB
    args.workdir.mkdir(parents=True, exist_ok=True)
    receipt = args.workdir / "result.json"
    # A failed compile or simulation must never leave a previous pass in place.
    record = {"schema": "rusteda.pulpissimo-ihp-adapter-simulation.v1",
              "result": "unverified", "coverage": None}
    receipt.write_text(json.dumps(record, indent=2) + "\n")
    wrapper = args.wrapper.read_text()
    if "module tc_sram #(" not in wrapper:
        raise SystemExit("wrapper does not contain the tc_sram adapter")
    sim_wrapper = wrapper[wrapper.index("module tc_sram #("):]
    (args.workdir / "tc_sram_sim.v").write_text(sim_wrapper)
    (args.workdir / "tb.v").write_text(args.tb.read_text())

    macro = args.ihp_verilog / "RM_IHPSG13_1P_1024x32_c2_bm_bist.v"
    core = args.ihp_verilog / "RM_IHPSG13_1P_core_behavioral_bm_bist.v"
    for path in (macro, core, args.workdir / "tb.v"):
        if not path.is_file():
            raise SystemExit(f"missing {path}")
    command = [
        args.verilator, "--binary", "--timing", "-j", str(args.jobs), "-Wno-fatal",
        "--top", "tb", "--Mdir", str(args.workdir / "obj_dir"),
        str(args.workdir / "tb.v"), str(args.workdir / "tc_sram_sim.v"),
        str(macro), str(core), "-DFUNCTIONAL",
    ]
    subprocess.run(command, check=True, cwd=args.workdir)
    run = subprocess.run([str(args.workdir / "obj_dir" / "Vtb")], text=True,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    print(run.stdout, end="")
    success = passed(run.returncode, run.stdout, builtin)
    record.update({
        "result": "pass" if success else "fail",
        "wrapper": {"path": str(args.wrapper.resolve()), "sha256": digest(args.wrapper)},
        "testbench": {"path": str(args.tb.resolve()), "sha256": digest(args.workdir / "tb.v")},
        "macro_verilog": {"path": str(macro), "sha256": digest(macro)},
        "core_verilog": {"path": str(core), "sha256": digest(core)},
        "command": command,
    })
    if success and builtin:
        record["coverage"] = ["read/write row 5 across 16 macros", "all 16 byte masks at address 7",
                              "disabled write at address 16383"]
    receipt.write_text(json.dumps(record, indent=2) + "\n")
    return 0 if success else 1


if __name__ == "__main__":
    raise SystemExit(main())
