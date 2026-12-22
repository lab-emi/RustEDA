#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Fair, reproducible, non-destructive same-host Apple Silicon RTL-to-GDS benchmark harness.

Compares RustEDA (`rusteda flow run --verify native`) against the native open-source
ASIC stack (`Verilator` + `Yosys/ABC` + `OpenROAD` + `OpenRCX` + `OpenSTA` + `KLayout` /
`Magic` + `Netgen`) on identical RTL, identical PDK files (SHA-256 verified), identical
Liberty voltage corners, identical SDC constraints, identical die/core areas, and
identical thread budgets.

Never overwrites historical benchmark directories: writes to a dedicated `--out-dir`.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import time
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parents[1]


def sha256_file(path: pathlib.Path) -> str | None:
    if not path.is_file():
        return None
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def discover_pdk(env_var: str, rel_glob: str, sub_suffix: str) -> pathlib.Path:
    override = os.environ.get(env_var)
    if override:
        p = pathlib.Path(override).expanduser().resolve()
        if p.is_dir():
            return p
    home_pdks = pathlib.Path.home() / "pdks"
    matches = sorted(home_pdks.glob(rel_glob))
    for m in matches:
        cand = m / sub_suffix if sub_suffix else m
        if cand.is_dir():
            return cand.resolve()
    raise FileNotFoundError(f"Could not discover PDK via ${env_var} or ~/pdks/{rel_glob}")


def discover_ihp_pdk(design_cfg: dict[str, Any] | None = None) -> pathlib.Path:
    if design_cfg and design_cfg.get("pdk_root"):
        p = pathlib.Path(design_cfg["pdk_root"]).expanduser()
        if p.is_dir():
            return p.resolve()
    return discover_pdk("RUSTEDA_IHP_ROOT", "ihp-open-pdk/*/root/ihp-sg13g2", "")


def discover_sky130_pdk(design_cfg: dict[str, Any] | None = None) -> pathlib.Path:
    if design_cfg and design_cfg.get("pdk_root"):
        p = pathlib.Path(design_cfg["pdk_root"]).expanduser()
        if p.is_dir():
            return p.resolve()
    return discover_pdk(
        "RUSTEDA_SKY130_ROOT",
        "sky130/*/root/ciel/sky130/versions/*/sky130A",
        "",
    )


def _safe_subdir(base: pathlib.Path, *parts: str) -> pathlib.Path:
    for part in parts:
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", part) or part in (".", ".."):
            raise ValueError(f"unsafe subdirectory component {part!r}")
    root = base.resolve()
    target = root.joinpath(*parts).resolve()
    if not target.is_relative_to(root) or target == root:
        raise ValueError(f"target path {target} escapes base {root}")
    return target


def discover_openroad() -> pathlib.Path:
    override = os.environ.get("OPENROAD_BIN")
    if override and pathlib.Path(override).is_file():
        return pathlib.Path(override).resolve()
    for cand in (
        ROOT / ".work/ll-bin/openroad",
        ROOT / ".work/openroad-src/bazel-bin/openroad",
    ):
        if cand.exists():
            return cand.resolve()
    found = shutil.which("openroad")
    if found:
        return pathlib.Path(found).resolve()
    raise FileNotFoundError("openroad binary not found (set OPENROAD_BIN)")


def build_env() -> dict[str, str]:
    env = os.environ.copy()
    extra = [
        str(pathlib.Path.home() / ".cargo/bin"),
        str(ROOT / ".work/ll-bin"),
        str(pathlib.Path.home() / "bin"),
        "/opt/homebrew/bin",
    ]
    env["PATH"] = ":".join(extra + [env.get("PATH", "")])
    return env


def run_timed(
    cmd: list[str],
    cwd: pathlib.Path,
    log_path: pathlib.Path,
    env: dict[str, str],
    allow_fail: bool = False,
    timeout_s: int = 900,
) -> dict[str, Any]:
    t0 = time.perf_counter()
    res = subprocess.run(
        ["/usr/bin/time", "-l"] + cmd,
        cwd=str(cwd),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=timeout_s,
    )
    wall = time.perf_counter() - t0
    rss_bytes = 0
    m = re.search(r"(\d+)\s+maximum resident set size", res.stderr)
    if m:
        rss_bytes = int(m.group(1))
    log_path.parent.mkdir(parents=True, exist_ok=True)
    log_path.write_text(
        f"$ {' '.join(cmd)}\n"
        f"=== EXIT {res.returncode} ({wall:.3f}s, peak_rss={rss_bytes / 1048576:.2f} MiB) ===\n"
        f"--- STDOUT ---\n{res.stdout}\n--- STDERR ---\n{res.stderr}\n"
    )
    if res.returncode != 0 and not allow_fail:
        raise RuntimeError(f"Command failed ({res.returncode}): {' '.join(cmd)} (see {log_path})")
    return {
        "rc": res.returncode,
        "wall_s": round(wall, 3),
        "peak_rss_mib": round(rss_bytes / 1048576.0, 2),
        "stdout": res.stdout,
        "stderr": res.stderr,
    }


def def_wirelength_and_vias(def_path: pathlib.Path) -> tuple[float, int]:
    """Exact Manhattan centerline wirelength (um) and via count over ordinary routed NETS.

    Handles wildcard `*` coordinates, `NEW` sub-paths, DEF point extensions `( x y ext )`,
    and stacked vias (multiple via names at the same vertex).
    """
    if not def_path.is_file():
        return 0.0, 0
    txt = def_path.read_text(errors="replace")
    m = re.search(r"UNITS\s+DISTANCE\s+MICRONS\s+(\d+)", txt)
    dbu = float(m.group(1)) if m else 1000.0
    in_nets = False
    in_routed = False
    wl_dbu = 0.0
    vias = 0
    prev: tuple[int, int] | None = None
    keywords = {
        "(", ")", ";", "+", "NEW", "ROUTED", "FIXED", "COVER", "NOSHIELD",
        "SHAPE", "RECT", "MASK", "TAPER", "TAPERRULE", "STYLE", "VIRTUAL",
        "PROPERTY", "USE", "WEIGHT", "SOURCE", "ORIGINAL", "XTALK", "NONDEFAULTRULE",
    }
    for line in txt.splitlines():
        s = line.strip()
        if not s or s.startswith("#"):
            continue
        if s.startswith("NETS "):
            in_nets = True
            continue
        if in_nets and s.startswith("END NETS"):
            break
        if not in_nets:
            continue
        tokens = s.split()
        i = 0
        while i < len(tokens):
            tok = tokens[i]
            if tok in ("ROUTED", "NEW"):
                in_routed = True
                prev = None
                i += 2  # skip layer name
                continue
            if tok == ";":
                in_routed = False
                prev = None
                i += 1
                continue
            if tok == "+":
                if i + 1 < len(tokens) and tokens[i + 1] in ("ROUTED", "FIXED", "COVER"):
                    i += 1
                    continue
                in_routed = False
                prev = None
                i += 1
                continue
            if in_routed and tok == "RECT":
                # Skip RECT ( dx1 dy1 dx2 dy2 )
                i += 1
                if i < len(tokens) and tokens[i] == "(":
                    while i < len(tokens) and tokens[i] != ")":
                        i += 1
                    i += 1
                continue
            if in_routed and tok in ("MASK", "TAPERRULE", "STYLE", "SHAPE"):
                i += 2
                continue
            if in_routed and tok in ("TAPER", "VIRTUAL"):
                i += 1
                continue
            if in_routed and tok == "(":
                close = i + 1
                while close < len(tokens) and tokens[close] != ")":
                    close += 1
                if close < len(tokens) and close >= i + 3:
                    x_s, y_s = tokens[i + 1], tokens[i + 2]
                    try:
                        if prev is not None:
                            px, py = prev
                            nx = px if x_s == "*" else int(x_s)
                            ny = py if y_s == "*" else int(y_s)
                            wl_dbu += abs(nx - px) + abs(ny - py)
                            prev = (nx, ny)
                        elif x_s != "*" and y_s != "*":
                            prev = (int(x_s), int(y_s))
                    except ValueError:
                        prev = None
                    i = close + 1
                    while i < len(tokens) and tokens[i] not in keywords:
                        vias += 1
                        i += 1
                    continue
            i += 1
    return round(wl_dbu / dbu, 1), vias


def parse_netgen_final_result(report_path: pathlib.Path) -> dict[str, Any]:
    """Strictly parse the final Netgen summary line (never matching subcircuit lines)."""
    if not report_path.is_file():
        return {"passed": False, "final_result": "missing_report"}
    text = report_path.read_text(errors="replace")
    finals = re.findall(r"^Final result:\s*(.+)$", text, re.M)
    if not finals:
        return {"passed": False, "final_result": "missing_final_result_line"}
    last = finals[-1].strip()
    passed = last in (
        "Circuits match uniquely.",
        "Netlists match uniquely.",
        "Circuits match correctly.",
        "Netlists match correctly.",
    )
    prop_errs = bool(re.search(r"The following cells had property errors:", text))
    return {
        "passed": passed and not prop_errs,
        "final_result": last,
        "has_property_errors": prop_errs,
    }


def tracks_tcl_from_info(tracks_info: pathlib.Path) -> str:
    layers: dict[str, dict[str, tuple[str, str]]] = {}
    for line in tracks_info.read_text().splitlines():
        parts = line.split()
        if len(parts) == 4:
            layer, axis, off, pitch = parts
            layers.setdefault(layer, {})[axis.upper()] = (off, pitch)
    cmds = []
    for layer, axes in layers.items():
        args = [f"make_tracks {layer}"]
        if "X" in axes:
            args.append(f"-x_offset {axes['X'][0]} -x_pitch {axes['X'][1]}")
        if "Y" in axes:
            args.append(f"-y_offset {axes['Y'][0]} -y_pitch {axes['Y'][1]}")
        cmds.append(" ".join(args))
    return "\n".join(cmds)


def run_opensta_corner(
    top: str,
    verilog: pathlib.Path,
    spef: pathlib.Path,
    sdc: pathlib.Path,
    lib_path: pathlib.Path,
    period: float,
    threads: int,
    workdir: pathlib.Path,
    tag: str,
    env: dict[str, str],
) -> dict[str, Any]:
    stcl = workdir / f"sta_{tag}.tcl"
    stcl.write_text(
        "set_cmd_units -time ns -capacitance pF -current mA -voltage V -resistance kOhm -distance um\n"
        f"read_liberty {lib_path}\n"
        f"read_verilog {verilog}\n"
        f"link_design {top}\n"
        f"read_sdc {sdc}\n"
        f"read_spef {spef}\n"
        "set_propagated_clock [all_clocks]\n"
        "set_power_activity -input -activity 0.1\n"
        "report_worst_slack -max -digits 4\n"
        "report_worst_slack -min -digits 4\n"
        "report_check_types -max_slew -max_capacitance -max_fanout -violators\n"
        "report_power\n"
        "exit\n"
    )
    r = run_timed(["sta", "-threads", str(threads), "-exit", str(stcl)], workdir, workdir / f"sta_{tag}.log", env)
    out = r["stdout"]
    mmax = re.search(r"worst slack max\s+([+-]?[0-9.]+)", out)
    mmin = re.search(r"worst slack min\s+([+-]?[0-9.]+)", out)
    wns = float(mmax.group(1)) if mmax else None
    whs = float(mmin.group(1)) if mmin else None
    slew_v = cap_v = fan_v = 0
    sec = None
    for line in out.splitlines():
        s = line.strip()
        if s.startswith("max slew"):
            sec = "slew"
            continue
        if s.startswith("max capacitance"):
            sec = "cap"
            continue
        if s.startswith("max fanout"):
            sec = "fan"
            continue
        if s.startswith("Group ") or s.startswith("Total "):
            sec = None
        if sec and "VIOLATED" in s:
            if sec == "slew":
                slew_v += 1
            elif sec == "cap":
                cap_v += 1
            elif sec == "fan":
                fan_v += 1
    fmax = round(1000.0 / (period - wns), 2) if wns is not None and period > wns else None
    pwr = None
    mp = re.search(r"^Total\s+\S+\s+\S+\s+\S+\s+(\S+)", out, re.M)
    if mp:
        pwr = round(float(mp.group(1)) * 1000.0, 4)
    return {
        "wall_s": r["wall_s"],
        "peak_rss_mib": r["peak_rss_mib"],
        "wns_ns": wns,
        "whs_ns": whs,
        "fmax_mhz": fmax,
        "slew_viol": slew_v,
        "cap_viol": cap_v,
        "fanout_viol": fan_v,
        "power_mw": pwr,
    }


def run_ihp_klayout_lvs(
    top: str,
    gds: pathlib.Path,
    powered_v: pathlib.Path,
    ihp_pdk: pathlib.Path,
    threads: int,
    workdir: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    """Run official IHP KLayout full LVS (`sg13g2.lvs`, `net_only=false`) against powered Verilog."""
    cell_cdl = ihp_pdk / "libs.ref/sg13g2_stdcell/cdl/sg13g2_stdcell.cdl"
    ys = workdir / "powered_to_json.ys"
    jpath = workdir / "powered.json"
    ys.write_text(f"read_verilog {powered_v}\nhierarchy -top {top}\nwrite_json {jpath}\n")
    r_ys = run_timed(["yosys", "-q", "-s", str(ys)], workdir, workdir / "lvs_yosys_json.log", env, allow_fail=True)
    if r_ys["rc"] != 0 or not jpath.is_file():
        return {"passed": False, "wall_s": r_ys["wall_s"], "error": "yosys_json_failed"}

    cdl_txt = cell_cdl.read_text()
    subckt_pins: dict[str, list[str]] = {}
    for m in re.finditer(r"^\.SUBCKT\s+(\S+)\s+([^\n]+(?:\n\+[^\n]+)*)", cdl_txt, re.M | re.I):
        pins = re.sub(r"\n\+", " ", m.group(2)).split()
        subckt_pins[m.group(1)] = pins

    nj = json.loads(jpath.read_text())
    mod = nj["modules"][top]
    bit_name: dict[int, str] = {}
    for nname, ndata in mod["netnames"].items():
        bits = ndata["bits"]
        for idx, b in enumerate(bits):
            if isinstance(b, int):
                nm = nname if len(bits) == 1 else f"{nname}[{idx}]"
                if b not in bit_name or not nname.startswith("$"):
                    bit_name[b] = nm
    port_names = []
    for pname, pdata in mod["ports"].items():
        bits = pdata["bits"]
        if len(bits) == 1:
            port_names.append(pname)
        else:
            for idx in range(len(bits)):
                port_names.append(f"{pname}[{idx}]")

    sp_lines = [f"* Schematic SPICE for {top}", cdl_txt, f".SUBCKT {top} " + " ".join(port_names)]
    for cname, cdata in mod["cells"].items():
        ctype = cdata["type"]
        if ctype not in subckt_pins:
            continue
        pins = subckt_pins[ctype]
        conns = cdata["connections"]
        pin_to_net: dict[str, str] = {}
        for pn, bits in conns.items():
            if len(bits) == 1:
                b = bits[0]
                pin_to_net[pn] = bit_name.get(b, f"n_{b}") if isinstance(b, int) else f"const_{b}"
            else:
                for idx, b in enumerate(bits):
                    pin_to_net[f"{pn}[{idx}]"] = bit_name.get(b, f"n_{b}") if isinstance(b, int) else f"const_{b}"
        ordered = [pin_to_net.get(p, p if p in ("VDD", "VSS") else f"open_{cname}_{p}") for p in pins]
        safe_c = re.sub(r"[^A-Za-z0-9_]", "_", cname)
        sp_lines.append(f"X{safe_c} " + " ".join(ordered) + f" {ctype}")
    sp_lines.append(f".ENDS {top}\n")
    sch_cdl = workdir / f"{top}.sch.cdl"
    sch_cdl.write_text("\n".join(sp_lines))

    lvsdb = workdir / "klayout.lvsdb"
    lvslog = workdir / "klayout_lvs.log"
    ext_cir = workdir / "klayout_ext.cir"
    r_kl = run_timed(
        [
            "klayout", "-zz", "-r", str(ihp_pdk / "libs.tech/klayout/tech/lvs/sg13g2.lvs"),
            "-rd", f"thr={threads}", "-rd", f"threads={threads}", "-rd", "run_mode=deep",
            "-rd", f"topcell={top}", "-rd", f"input={gds}",
            "-rd", f"schematic={sch_cdl}", "-rd", f"report={lvsdb}",
            "-rd", f"log={lvslog}", "-rd", f"target_netlist={ext_cir}",
            "-rd", "net_only=false", "-rd", "top_lvl_pins=false",
            "-rd", "ignore_top_ports_mismatch=false",
        ],
        workdir,
        workdir / "klayout_lvs_cmd.log",
        env,
        allow_fail=True,
    )
    log_txt = (lvslog.read_text(errors="replace") if lvslog.is_file() else "") + r_kl["stdout"] + r_kl["stderr"]
    passed = r_ys["rc"] == 0 and r_kl["rc"] == 0 and "Congratulations! Netlists match." in log_txt
    return {
        "passed": passed,
        "rc": r_kl["rc"],
        "yosys_rc": r_ys["rc"],
        "wall_s": round(r_ys["wall_s"] + r_kl["wall_s"], 3),
        "klayout_wall_s": r_kl["wall_s"],
        "peak_rss_mib": r_kl["peak_rss_mib"],
    }


def run_ihp_klayout_drc(
    top: str,
    gds: pathlib.Path,
    ihp_pdk: pathlib.Path,
    threads: int,
    workdir: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    main_rdb = workdir / "klayout_main.lyrdb"
    ant_rdb = workdir / "klayout_ant.lyrdb"
    for stale in (main_rdb, ant_rdb):
        if stale.exists():
            stale.unlink()
    r_main = run_timed(
        [
            "klayout", "-zz", "-r", str(ihp_pdk / "libs.tech/klayout/tech/drc/ihp-sg13g2.drc"),
            "-rd", f"input={gds}", "-rd", f"topcell={top}",
            "-rd", f"report={main_rdb}",
            "-rd", f"log={workdir}/klayout_main.log",
            "-rd", "no_recommended=true", "-rd", "run_mode=deep", "-rd", f"threads={threads}",
        ],
        workdir, workdir / "klayout_drc_main.log", env, allow_fail=True,
    )
    r_ant = run_timed(
        [
            "klayout", "-zz", "-r", str(ihp_pdk / "libs.tech/klayout/tech/drc/rule_decks/antenna.drc"),
            "-rd", f"input={gds}", "-rd", f"topcell={top}",
            "-rd", f"report={ant_rdb}",
            "-rd", f"log={workdir}/klayout_ant.log",
            "-rd", f"threads={threads}",
        ],
        workdir, workdir / "klayout_drc_ant.log", env, allow_fail=True,
    )
    main_v = main_rdb.read_text(errors="replace").count("<item>") if (r_main["rc"] == 0 and main_rdb.is_file()) else -1
    ant_v = ant_rdb.read_text(errors="replace").count("<item>") if (r_ant["rc"] == 0 and ant_rdb.is_file()) else -1
    return {
        "main_rc": r_main["rc"],
        "ant_rc": r_ant["rc"],
        "main_wall_s": r_main["wall_s"],
        "ant_wall_s": r_ant["wall_s"],
        "total_wall_s": round(r_main["wall_s"] + r_ant["wall_s"], 3),
        "peak_rss_mib": max(r_main["peak_rss_mib"], r_ant["peak_rss_mib"]),
        "drc_main_violations": main_v,
        "drc_ant_violations": ant_v,
    }


def run_sky130_magic_netgen(
    top: str,
    gds: pathlib.Path,
    powered_v: pathlib.Path,
    sky_pdk: pathlib.Path,
    workdir: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    """Run SKY130 Magic DRC + antenna + LVS extraction using official `sky130A.magicrc` + Netgen."""
    magic_env = env.copy()
    magic_env["PDK_ROOT"] = str(sky_pdk.parent)
    magicrc = sky_pdk / "libs.tech/magic/sky130A.magicrc"
    cell_spice = sky_pdk / "libs.ref/sky130_fd_sc_hd/spice/sky130_fd_sc_hd.spice"
    setup_tcl = sky_pdk / "libs.tech/netgen/sky130A_setup.tcl"
    ext_sp = workdir / f"{top}_magic.spice"
    ng_out = workdir / "netgen_lvs.out"
    for stale in (ext_sp, ng_out):
        if stale.exists():
            stale.unlink()
    mag_tcl = workdir / "magic_drc_ant_ext.tcl"
    mag_tcl.write_text(
        "drc euclidean on\n"
        "drc style drc(full)\n"
        "drc off\n"
        f"gds read {gds}\n"
        f"load {top}\n"
        "select top cell\n"
        "expand\n"
        "drc on\n"
        "drc check\n"
        "drc catchup\n"
        "set drc_tot [drc list count total]\n"
        'puts "MAGIC_DRC_TOTAL=$drc_tot"\n'
        "extract do local\n"
        "extract no all\n"
        "extract all\n"
        "feedback clear\n"
        "antennacheck debug\n"
        "antennacheck\n"
        "ext2spice lvs\n"
        f"ext2spice -o {ext_sp}\n"
        "quit -noprompt\n"
    )
    r_mag = run_timed(
        ["magic", "-dnull", "-noconsole", "-rcfile", str(magicrc), str(mag_tcl)],
        workdir, workdir / "magic_drc_ext.log", magic_env, allow_fail=True,
    )
    dm = re.search(r"MAGIC_DRC_TOTAL=(\d+)", r_mag["stdout"])
    drc_v = int(dm.group(1)) if (r_mag["rc"] == 0 and dm) else -1
    ant_v = len(re.findall(r"Antenna violation", r_mag["stdout"] + r_mag["stderr"], re.I)) if r_mag["rc"] == 0 else -1

    ng_tcl = workdir / "netgen.tcl"
    ng_tcl.write_text(
        f"set c1 [readnet spice {ext_sp}]\n"
        f"set c2 [readnet spice {cell_spice}]\n"
        f"readnet verilog {powered_v} $c2\n"
        f'lvs "$c1 {top}" "$c2 {top}" {setup_tcl} {ng_out}\n'
        "quit\n"
    )
    r_ng = run_timed(["netgen", "-batch", "source", str(ng_tcl)], workdir, workdir / "netgen_lvs.log", env, allow_fail=True)
    ng_verdict = parse_netgen_final_result(ng_out) if r_mag["rc"] == 0 and ext_sp.is_file() else {"passed": False, "final_result": "magic_failed"}
    if r_ng["rc"] != 0:
        ng_verdict = {"passed": False, "final_result": f"netgen_rc_{r_ng['rc']}"}
    return {
        "magic_rc": r_mag["rc"],
        "netgen_rc": r_ng["rc"],
        "magic_wall_s": r_mag["wall_s"],
        "magic_peak_rss_mib": r_mag["peak_rss_mib"],
        "drc_main_violations": drc_v,
        "drc_ant_violations": ant_v,
        "netgen_wall_s": r_ng["wall_s"],
        "netgen_peak_rss_mib": r_ng["peak_rss_mib"],
        "lvs": ng_verdict,
    }


def run_yosys_cec(
    top: str,
    lib_tt: pathlib.Path,
    gold_v: pathlib.Path,
    gate_v: pathlib.Path,
    workdir: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    ys = workdir / "cec.ys"
    ys.write_text(
        f"read_liberty -lib {lib_tt}\n"
        f"read_verilog {gold_v}\n"
        f"prep -top {top}\n"
        "design -stash gold\n"
        f"read_liberty -lib {lib_tt}\n"
        f"read_verilog {gate_v}\n"
        f"prep -top {top}\n"
        "design -stash gate\n"
        f"design -copy-from gold -as gold {top}\n"
        f"design -copy-from gate -as gate {top}\n"
        "equiv_make gold gate equiv\n"
        "equiv_simple -undef\n"
        "equiv_induct -undef\n"
        "equiv_status -assert\n"
    )
    r = run_timed(["yosys", "-q", "-s", str(ys)], workdir, workdir / "cec.log", env, allow_fail=True)
    return {"passed": r["rc"] == 0, "rc": r["rc"], "wall_s": r["wall_s"]}


def inspect_rusteda_gpu_telemetry(run_dir: pathlib.Path) -> dict[str, Any]:
    """Audit EVERY step artifact and receipt to confirm empirically whether any GPU backend ran."""
    backends: dict[str, Any] = {}
    gpu_steps: list[str] = []
    synth_json = run_dir / "artifacts/synth/synthesis.json"
    if synth_json.is_file():
        s = json.loads(synth_json.read_text())
        mb = s.get("map_backend", "unknown")
        backends["synth_map_backend"] = mb
        if mb not in ("cpu", "unknown"):
            gpu_steps.append(f"synth:{mb}")
    steps_dir = run_dir / "steps"
    steps_checked = 0
    if steps_dir.is_dir():
        for rp in sorted(steps_dir.glob("*.receipt.json")):
            d = json.loads(rp.read_text())
            step_name = d.get("step") or d.get("name") or rp.stem
            steps_checked += 1
            for proc in d.get("processes", d.get("commands", [])):
                args = proc.get("arguments") or proc.get("args") or []
                if "--device" in args:
                    idx = args.index("--device")
                    if idx + 1 < len(args):
                        backends[f"{step_name}_arg_device"] = args[idx + 1]
    art_dir = run_dir / "artifacts"
    artifact_telemetry_found = 0
    if art_dir.is_dir():
        for jp in sorted(art_dir.rglob("*.json")):
            if jp.stat().st_size > 2_000_000:
                continue
            try:
                data = json.loads(jp.read_text())
            except Exception:
                continue
            if isinstance(data, dict):
                rel = str(jp.relative_to(art_dir))
                for key in ("device_selected", "selected_device", "backend", "map_backend", "accelerator"):
                    val = data.get(key)
                    if isinstance(val, str):
                        artifact_telemetry_found += 1
                        backends[f"{rel}:{key}"] = val
                        if val.lower() in ("metal", "cuda", "gpu"):
                            gpu_steps.append(f"{rel}:{key}={val}")
                for nested_key in ("device", "device_decision"):
                    dd = data.get(nested_key)
                    if isinstance(dd, dict):
                        sel = dd.get("selected")
                        g_used = dd.get("gpu_used")
                        if sel is not None or g_used is not None:
                            artifact_telemetry_found += 1
                            backends[f"{rel}:{nested_key}"] = sel if sel is not None else g_used
                        if (isinstance(sel, str) and sel.lower() in ("metal", "cuda", "gpu")) or g_used is True:
                            gpu_steps.append(f"{rel}:{nested_key}={sel or g_used}")
    return {
        "gpu_used": len(gpu_steps) > 0,
        "gpu_steps": sorted(set(gpu_steps)),
        "steps_checked": steps_checked,
        "artifact_telemetry_found": artifact_telemetry_found,
        "observed_backends": backends,
    }


def collect_provenance(rusteda_bin: pathlib.Path, openroad_bin: pathlib.Path, env: dict[str, str]) -> dict[str, Any]:
    def cmd_out(cmd: list[str]) -> str:
        try:
            r = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=15)
            return (r.stdout.strip() or r.stderr.strip()).splitlines()[0] if (r.stdout or r.stderr) else ""
        except Exception:
            return ""

    load1, load5, load15 = os.getloadavg()
    submodules: dict[str, Any] = {}
    for sub in sorted((ROOT / "modules").iterdir()):
        if not (sub / ".git").exists():
            continue
        sha = cmd_out(["git", "-C", str(sub), "rev-parse", "HEAD"])
        dirty = bool(subprocess.run(["git", "-C", str(sub), "status", "--porcelain"], capture_output=True, text=True).stdout.strip())
        submodules[sub.name] = {"commit": sha, "dirty": dirty}

    root_sha = cmd_out(["git", "-C", str(ROOT), "rev-parse", "HEAD"])
    root_dirty = bool(subprocess.run(["git", "-C", str(ROOT), "status", "--porcelain"], capture_output=True, text=True).stdout.strip())

    bins = {
        "rusteda": rusteda_bin,
        "rustsys": ROOT / ".work/target/RustSys/release/rustsys",
        "rustroad": ROOT / ".work/target/RustROAD/release/rustroad",
        "ruststa": ROOT / ".work/target/RustSTA/release/ruststa",
        "rustrcx": ROOT / ".work/target/RustRCX/release/rustrcx",
        "rustdrc": ROOT / ".work/target/RustDRC/release/rustdrc",
        "rustlvs": ROOT / ".work/target/RustLVS/release/rustlvs",
        "openroad": openroad_bin,
    }
    bin_hashes = {k: sha256_file(v) for k, v in bins.items()}

    return {
        "timestamp_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "host": {
            "cpu": cmd_out(["sysctl", "-n", "machdep.cpu.brand_string"]),
            "logical_cores": os.cpu_count(),
            "memory_gib": round(int(cmd_out(["sysctl", "-n", "hw.memsize"]) or "0") / (1024**3), 2),
            "os": f"macOS {cmd_out(['sw_vers', '-productVersion'])} ({cmd_out(['sw_vers', '-buildVersion'])}, {platform.machine()})",
            "loadavg_1_5_15": [round(load1, 2), round(load5, 2), round(load15, 2)],
        },
        "tools": {
            "rustc": cmd_out(["rustc", "--version"]),
            "yosys": cmd_out(["yosys", "-V"]),
            "opensta": cmd_out(["sta", "-version"]),
            "klayout": cmd_out(["klayout", "-v"]),
            "magic": cmd_out(["magic", "--version"]),
            "verilator": cmd_out(["verilator", "--version"]),
            "openroad_sha256": bin_hashes.get("openroad"),
        },
        "git": {
            "superproject": {"commit": root_sha, "dirty": root_dirty},
            "submodules": submodules,
        },
        "binary_sha256": bin_hashes,
    }


def run_rusteda_design(
    design_key: str,
    design_json: pathlib.Path,
    rusteda_bin: pathlib.Path,
    out_base: pathlib.Path,
    threads: int,
    pdk_root: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    cfg = json.loads(design_json.read_text())
    top = cfg.get("top_module") or cfg["design_name"]
    pdk = cfg["pdk"]
    period = float(cfg["clock_period_ns"])

    runs: dict[str, Any] = {}
    for mode in ("auto", "cpu"):
        rdir = _safe_subdir(out_base, f"rusteda_{mode}", design_key)
        if rdir.exists():
            shutil.rmtree(rdir)
        rdir.mkdir(parents=True)
        res = run_timed(
            [
                str(rusteda_bin), "flow", "run",
                "--config", str(design_json),
                "--output", str(rdir),
                "--verify", "native",
                "--threads", str(threads),
                "--device", mode,
                "--format", "json",
            ],
            ROOT,
            rdir / "outer_time.log",
            env,
            allow_fail=True,
        )
        receipt = json.loads((rdir / "flow-receipt.json").read_text()) if (rdir / "flow-receipt.json").is_file() else {}
        gds = rdir / "artifacts/export_gds/design.gds"
        spef = rdir / "artifacts/extract/design.nom.spef"
        gpu_audit = inspect_rusteda_gpu_telemetry(rdir)
        steps_s = {}
        for st in receipt.get("steps", []):
            key = st.get("step") or st.get("name")
            if key:
                steps_s[key] = round(float(st.get("elapsed_seconds", 0.0)), 3)
        mfg_metrics = receipt.get("manufacturability", {}).get("metrics", {})
        mfg_passed = mfg_metrics.get("passed")
        mfg_total = (
            sum(
                int(mfg_metrics.get(k, 0) or 0)
                for k in ("passed", "failed_or_blocked", "missing", "partial")
            )
            if mfg_metrics
            else None
        )
        runs[mode] = {
            "rc": res["rc"],
            "outer_wall_s": res["wall_s"],
            "outer_peak_rss_mib": res["peak_rss_mib"],
            "flow_elapsed_s": round(float(receipt.get("elapsed_seconds", 0.0)), 3),
            "flow_ok": receipt.get("ok"),
            "manufacturability_ok": receipt.get("manufacturability", {}).get("ok"),
            "manufacturability_passed": mfg_passed,
            "manufacturability_total": mfg_total,
            "gds_sha256": sha256_file(gds),
            "spef_sha256": sha256_file(spef),
            "gpu_audit": gpu_audit,
            "steps_s": steps_s,
            "run_dir": str(rdir),
        }

    auto_dir = pathlib.Path(runs["auto"]["run_dir"])
    routed_def = auto_dir / "artifacts/close_antenna/routed.def"
    if not routed_def.is_file():
        routed_def = auto_dir / "artifacts/route/routed.def"
    routed_v = auto_dir / "artifacts/close_antenna/routed.v"
    if not routed_v.is_file():
        routed_v = auto_dir / "artifacts/route/routed.v"
    mapped_v = auto_dir / "artifacts/synth/mapped.v"
    powered_v = auto_dir / "artifacts/lvs/powered.v"
    gds = auto_dir / "artifacts/export_gds/design.gds"
    spef = auto_dir / "artifacts/extract/design.nom.spef"
    sdc = auto_dir / "artifacts/prepare_inputs/design.sdc"
    wl_um, vias = def_wirelength_and_vias(routed_def)
    non_filler_area_um2 = None
    dens_path = auto_dir / "artifacts/check_density/report.json"
    if dens_path.is_file():
        dens = json.loads(dens_path.read_text())
        dbu = float(dens.get("dbu_per_um", 1000))
        nf_dbu2 = dens.get("area_dbu2", {}).get("final_nonfiller_standard_cells")
        if nf_dbu2 is not None and dbu > 0:
            non_filler_area_um2 = round(float(nf_dbu2) / (dbu * dbu), 1)

    # Independent OpenSTA & external signoff on RustEDA output (using exact same SDC & PDK!)
    ref_dir = _safe_subdir(out_base, "rusteda_referee", design_key)
    if ref_dir.exists():
        shutil.rmtree(ref_dir)
    ref_dir.mkdir(parents=True)
    opensta_res: dict[str, Any] = {}
    ext_signoff: dict[str, Any] = {}
    if pdk == "ihp-sg13g2":
        libs = {
            "ss_1p35v": pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_slow_1p35V_125C.lib",
            "tt_1p50v": pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_typ_1p50V_25C.lib",
            "ff_1p65v": pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_fast_1p65V_m40C.lib",
            "ss_1p08v": pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_slow_1p08V_125C.lib",
            "tt_1p20v": pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_typ_1p20V_25C.lib",
        }
        for cname, lp in libs.items():
            opensta_res[cname] = run_opensta_corner(top, routed_v, spef, sdc, lp, period, threads, ref_dir, cname, env)
        ext_signoff["klayout_drc"] = run_ihp_klayout_drc(top, gds, pdk_root, threads, ref_dir, env)
        ext_signoff["klayout_lvs"] = run_ihp_klayout_lvs(top, gds, powered_v, pdk_root, threads, ref_dir, env)
        ext_signoff["yosys_cec"] = run_yosys_cec(top, libs["tt_1p50v"], mapped_v, routed_v, ref_dir, env)
    else:
        libs = {
            "ss": pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__ss_100C_1v60.lib",
            "tt": pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__tt_025C_1v80.lib",
            "ff": pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__ff_n40C_1v95.lib",
        }
        for cname, lp in libs.items():
            opensta_res[cname] = run_opensta_corner(top, routed_v, spef, sdc, lp, period, threads, ref_dir, cname, env)
        ext_signoff["magic_netgen"] = run_sky130_magic_netgen(top, gds, powered_v, pdk_root, ref_dir, env)
        ext_signoff["yosys_cec"] = run_yosys_cec(top, libs["tt"], mapped_v, routed_v, ref_dir, env)

    st = runs["auto"]["steps_s"]
    rtl_to_gds_s = round(
        sum(
            st.get(k, 0.0)
            for k in (
                "lint", "synth", "prepare_inputs", "floorplan", "import_pdk",
                "place", "cts", "resize", "route", "close_antenna", "fill", "export_gds",
            )
        ),
        3,
    )
    lec_2x_s = round(st.get("lec", 0.0) + st.get("lec_routed", 0.0), 3)

    return {
        "auto": runs["auto"],
        "cpu": runs["cpu"],
        "auto_vs_cpu_gds_identical": (
            runs["auto"]["gds_sha256"] is not None
            and runs["auto"]["gds_sha256"] == runs["cpu"]["gds_sha256"]
        ),
        "auto_vs_cpu_spef_identical": (
            runs["auto"]["spef_sha256"] is not None
            and runs["auto"]["spef_sha256"] == runs["cpu"]["spef_sha256"]
        ),
        "rtl_to_gds_s": rtl_to_gds_s,
        "lec_2x_s": lec_2x_s,
        "non_filler_area_um2": non_filler_area_um2,
        "routed_wirelength_um": wl_um,
        "routed_vias": vias,
        "opensta": opensta_res,
        "external_signoff": ext_signoff,
    }


def run_oss_design(
    design_key: str,
    design_json: pathlib.Path,
    openroad_bin: pathlib.Path,
    out_base: pathlib.Path,
    threads: int,
    pdk_root: pathlib.Path,
    env: dict[str, str],
) -> dict[str, Any]:
    cfg = json.loads(design_json.read_text())
    top = cfg.get("top_module") or cfg["design_name"]
    pdk = cfg["pdk"]
    rtl = cfg["rtl_files"]
    clk = cfg["clock_port"]
    period = float(cfg["clock_period_ns"])
    die = cfg["die_area"]
    core = cfg["core_area"]

    workdir = _safe_subdir(out_base, "oss_native", design_key)
    if workdir.exists():
        shutil.rmtree(workdir)
    workdir.mkdir(parents=True)

    if pdk == "ihp-sg13g2":
        tech_lef = pdk_root / "libs.ref/sg13g2_stdcell/lef/sg13g2_tech.lef"
        cell_lef = pdk_root / "libs.ref/sg13g2_stdcell/lef/sg13g2_stdcell.lef"
        cell_gds = pdk_root / "libs.ref/sg13g2_stdcell/gds/sg13g2_stdcell.gds"
        # Match RustEDA's exact IHP voltage corners (1.50V TT / 1.35V SS / 1.65V FF)
        lib_tt = pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_typ_1p50V_25C.lib"
        lib_ss = pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_slow_1p35V_125C.lib"
        lib_ff = pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_fast_1p65V_m40C.lib"
        lib_ss_108 = pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_slow_1p08V_125C.lib"
        lib_tt_120 = pdk_root / "libs.ref/sg13g2_stdcell/lib/sg13g2_stdcell_typ_1p20V_25C.lib"
        rcx_rules = pdk_root / "libs.tech/librelane/openrcx/ihp-sg13g2.nom.magic.rules"
        if not rcx_rules.is_file():
            rcx_rules = pdk_root / "libs.tech/librelane/openrcx/IHP_rcx_patterns.rules"
        tracks_file = pdk_root / "libs.tech/librelane/sg13g2_stdcell/tracks.info"
        site = "CoreSite"
        tiehi, tielo = ("sg13g2_tiehi", "L_HI"), ("sg13g2_tielo", "L_LO")
        cts_bufs, cts_root = "sg13g2_buf_8 sg13g2_buf_4 sg13g2_buf_2", "sg13g2_buf_16"
        diode_cell = "sg13g2_antennanp"
        fill_cells = "sg13g2_fill_8 sg13g2_fill_4 sg13g2_fill_2 sg13g2_fill_1"
        dont_use = "sg13g2_lgcp_1 sg13g2_sighold sg13g2_slgcp_1 sg13g2_dfrbp_2"
        io_h, io_v = "Metal3", "Metal2"
        min_rt, max_rt, clk_min_rt = "Metal2", "TopMetal2", "Metal2"
        grt_adj_tcl = (
            "set_global_routing_layer_adjustment * 0.30\n"
            "set_global_routing_layer_adjustment Metal1 0.00\n"
            "set_global_routing_layer_adjustment Metal2 0.00\n"
            "set_global_routing_layer_adjustment Metal3 0.00\n"
            "set_global_routing_layer_adjustment Metal4 0.00\n"
            "set_global_routing_layer_adjustment Metal5 0.00\n"
            "set_global_routing_layer_adjustment TopMetal1 0.00\n"
            "set_global_routing_layer_adjustment TopMetal2 0.00"
        )
        wire_rc_sig, wire_rc_clk = "Metal2", "Metal4"
        insbuf_cell = "sg13g2_buf_1 A X"
        tap_cmd = ""
        vdd_net, vss_net, vdd_volts = "VDD", "VSS", 1.50
        pdn_rail, pdn_v, pdn_h = "Metal1", "TopMetal1", "TopMetal2"
    else:
        tech_lef = pdk_root / "libs.ref/sky130_fd_sc_hd/techlef/sky130_fd_sc_hd__nom.tlef"
        cell_lef = pdk_root / "libs.ref/sky130_fd_sc_hd/lef/sky130_fd_sc_hd.lef"
        cell_gds = pdk_root / "libs.ref/sky130_fd_sc_hd/gds/sky130_fd_sc_hd.gds"
        lib_tt = pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__tt_025C_1v80.lib"
        lib_ss = pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__ss_100C_1v60.lib"
        lib_ff = pdk_root / "libs.ref/sky130_fd_sc_hd/lib/sky130_fd_sc_hd__ff_n40C_1v95.lib"
        lib_ss_108 = lib_tt_120 = None
        rcx_rules = pdk_root / "libs.tech/librelane/rules.openrcx.sky130A.nom.calibre"
        tracks_file = pdk_root / "libs.tech/librelane/sky130_fd_sc_hd/tracks.info"
        site = "unithd"
        tiehi, tielo = ("sky130_fd_sc_hd__conb_1", "HI"), ("sky130_fd_sc_hd__conb_1", "LO")
        cts_bufs = "sky130_fd_sc_hd__clkbuf_8 sky130_fd_sc_hd__clkbuf_4 sky130_fd_sc_hd__clkbuf_2"
        cts_root = "sky130_fd_sc_hd__clkbuf_16"
        diode_cell = "sky130_fd_sc_hd__diode_2"
        fill_cells = "sky130_fd_sc_hd__fill_8 sky130_fd_sc_hd__fill_4 sky130_fd_sc_hd__fill_2 sky130_fd_sc_hd__fill_1"
        dont_use = "*_lp* *sdf* *probe* *dlygate* *dlymetal* sky130_fd_sc_hd__clkdly* sky130_fd_sc_hd__lpflow*"
        io_h, io_v = "met3", "met2"
        min_rt, max_rt, clk_min_rt = "met1", "met5", "met3"
        grt_adj_tcl = (
            "set_global_routing_layer_adjustment * 0.30\n"
            "set_global_routing_layer_adjustment li1 0.99\n"
            "set_global_routing_layer_adjustment met1 0.00\n"
            "set_global_routing_layer_adjustment met2 0.00\n"
            "set_global_routing_layer_adjustment met3 0.00\n"
            "set_global_routing_layer_adjustment met4 0.00\n"
            "set_global_routing_layer_adjustment met5 0.00"
        )
        wire_rc_sig, wire_rc_clk = "met2", "met4"
        insbuf_cell = "sky130_fd_sc_hd__buf_2 A X"
        tap_cmd = "tapcell -distance 13 -tapcell_master sky130_fd_sc_hd__tapvpwrvgnd_1 -endcap_master sky130_fd_sc_hd__decap_3"
        vdd_net, vss_net, vdd_volts = "VPWR", "VGND", 1.80
        pdn_rail, pdn_v, pdn_h = "met1", "met4", "met5"

    # Identical SDC constraints to RustEDA's generated design.sdc!
    sdc_path = workdir / "design.sdc"
    fanout_line = "set_max_fanout 16 [current_design]\n" if pdk == "sky130A" else ""
    sdc_path.write_text(
        f"create_clock -name design_clock -period {period:g} [get_ports {{{clk}}}]\n"
        f"set_input_delay -clock design_clock {period * 0.1:g} [all_inputs]\n"
        f"set_output_delay -clock design_clock {period * 0.1:g} [all_outputs]\n"
        f"{fanout_line}"
    )
    tracks_tcl = tracks_tcl_from_info(tracks_file)

    steps: dict[str, Any] = {}
    t_e2e_0 = time.perf_counter()

    steps["lint"] = run_timed(
        ["verilator", "--lint-only", "--top-module", top] + rtl,
        workdir, workdir / "01_lint.log", env, allow_fail=True,
    )

    ys_path = workdir / "synth.ys"
    reads = "\n".join(f"read_verilog -sv {f}" for f in rtl)
    ys_path.write_text(
        f"{reads}\n"
        f"hierarchy -check -top {top}\n"
        f"synth -top {top}\n"
        f"dfflibmap -liberty {lib_tt}\n"
        f"abc -D {int(period * 1000)} -liberty {lib_tt}\n"
        "setundef -zero\n"
        "splitnets\n"
        "opt_clean -purge\n"
        f"hilomap -singleton -hicell {tiehi[0]} {tiehi[1]} -locell {tielo[0]} {tielo[1]}\n"
        f"insbuf -buf {insbuf_cell}\n"
        f"stat -liberty {lib_tt}\n"
        f"write_verilog -noattr -noexpr -nohex -nodec {workdir}/mapped.v\n"
    )
    steps["synth"] = run_timed(["yosys", "-q", "-s", str(ys_path)], workdir, workdir / "02_synth.log", env)

    def run_or(stage: str, body: str) -> dict[str, Any]:
        tcl = workdir / f"{stage}.tcl"
        tcl.write_text(f"set_thread_count {threads}\n{body}\nexit\n")
        return run_timed([str(openroad_bin), "-no_init", "-exit", str(tcl)], workdir, workdir / f"{stage}.log", env)

    steps["floorplan"] = run_or(
        "03_floorplan",
        f"""
read_lef {tech_lef}
read_lef {cell_lef}
read_liberty {lib_tt}
read_verilog {workdir}/mapped.v
link_design {top}
read_sdc {sdc_path}
initialize_floorplan -die_area "{die[0]} {die[1]} {die[2]} {die[3]}" -core_area "{core[0]} {core[1]} {core[2]} {core[3]}" -site {site}
{tracks_tcl}
{tap_cmd}
add_global_connection -net {vdd_net} -pin_pattern "^(VDD|VPWR)$" -power
add_global_connection -net {vss_net} -pin_pattern "^(VSS|VGND)$" -ground
add_global_connection -net {vdd_net} -pin_pattern "^VPB$" -power
add_global_connection -net {vss_net} -pin_pattern "^VNB$" -ground
global_connect
set_voltage_domain -name CORE -power {vdd_net} -ground {vss_net}
define_pdn_grid -name stdcell_grid -starts_with POWER -voltage_domains CORE
add_pdn_stripe -grid stdcell_grid -layer {pdn_rail} -width {'0.44' if pdk == 'ihp-sg13g2' else '0.48'} -followpins
add_pdn_stripe -grid stdcell_grid -layer {pdn_v} -width {'2.2' if pdk == 'ihp-sg13g2' else '1.6'} -spacing {'4.0' if pdk == 'ihp-sg13g2' else '1.7'} -pitch {'75.6' if pdk == 'ihp-sg13g2' else '153.6'} -offset {'13.6' if pdk == 'ihp-sg13g2' else '16.32'} -starts_with POWER
add_pdn_stripe -grid stdcell_grid -layer {pdn_h} -width {'2.2' if pdk == 'ihp-sg13g2' else '1.6'} -spacing {'4.0' if pdk == 'ihp-sg13g2' else '1.7'} -pitch {'75.6' if pdk == 'ihp-sg13g2' else '153.18'} -offset {'13.6' if pdk == 'ihp-sg13g2' else '16.65'} -starts_with POWER
add_pdn_connect -grid stdcell_grid -layers "{pdn_rail} {pdn_v}"
add_pdn_connect -grid stdcell_grid -layers "{pdn_v} {pdn_h}"
pdngen
place_pins -hor_layers {io_h} -ver_layers {io_v}
write_db {workdir}/03_fp.odb
""",
    )

    m_util = re.search(r"Effective utilization:\s+([0-9.]+)", steps["floorplan"]["stdout"])
    eff_util = float(m_util.group(1)) if m_util else 0.35
    pl_density = min(0.85, round(eff_util + 0.10, 3))
    steps["place"] = run_or(
        "04_place",
        f"""
read_db {workdir}/03_fp.odb
read_liberty {lib_tt}
read_sdc {sdc_path}
set_wire_rc -signal -layer {wire_rc_sig}
set_wire_rc -clock -layer {wire_rc_clk}
set_routing_layers -signal {min_rt}-{max_rt} -clock {clk_min_rt}-{max_rt}
{grt_adj_tcl}
global_placement -density {pl_density} -routability_driven -pad_left 0 -pad_right 0
detailed_placement
check_placement -verbose
write_db {workdir}/04_place.odb
""",
    )

    steps["cts_resize"] = run_or(
        "05_cts_resize",
        f"""
read_db {workdir}/04_place.odb
read_liberty {lib_ss}
read_sdc {sdc_path}
set_wire_rc -signal -layer {wire_rc_sig}
set_wire_rc -clock -layer {wire_rc_clk}
set_dont_use {{{dont_use}}}
estimate_parasitics -placement
repair_design
detailed_placement
clock_tree_synthesis -root_buf {cts_root} -buf_list {{{cts_bufs}}} -sink_clustering_enable
set_propagated_clock [all_clocks]
estimate_parasitics -placement
repair_timing -setup -hold
detailed_placement
check_placement -verbose
write_db {workdir}/05_cts.odb
""",
    )

    steps["route"] = run_or(
        "06_route",
        f"""
read_db {workdir}/05_cts.odb
read_liberty {lib_ss}
read_sdc {sdc_path}
set_wire_rc -signal -layer {wire_rc_sig}
set_wire_rc -clock -layer {wire_rc_clk}
set_dont_use {{{dont_use}}}
set_routing_layers -signal {min_rt}-{max_rt} -clock {clk_min_rt}-{max_rt}
{grt_adj_tcl}
global_route -congestion_iterations 50 -allow_congestion
set_propagated_clock [all_clocks]
estimate_parasitics -global_routing
repair_design
repair_timing -setup -hold
detailed_placement
global_route -congestion_iterations 50 -allow_congestion
repair_antennas {diode_cell} -iterations 5
detailed_route -output_drc {workdir}/drt.drc -droute_end_iter 64 -verbose 0
check_antennas -report_file {workdir}/antennas.rpt
filler_placement {{{fill_cells}}}
write_db {workdir}/06_routed.odb
write_def {workdir}/routed.def
write_verilog -remove_cells "sg13g2_fill_* sg13g2_decap_* sg13g2_antennanp sky130_fd_sc_hd__fill_* sky130_fd_sc_hd__decap_* sky130_fd_sc_hd__tap* sky130_fd_sc_hd__diode_*" {workdir}/routed.v
write_verilog -include_pwr_gnd {workdir}/routed.pnl.v
report_design_area
""",
    )

    if pdk == "ihp-sg13g2":
        gds_py = workdir / "stream_gds.py"
        gds_py.write_text(
            f"import pya\n"
            f"opt = pya.LoadLayoutOptions()\n"
            f"opt.lefdef_config.lef_files = [{str(tech_lef)!r}, {str(cell_lef)!r}]\n"
            f"opt.lefdef_config.read_lef_with_def = False\n"
            f"opt.lefdef_config.produce_via_geometry = True\n"
            f"opt.lefdef_config.produce_pin_names = True\n"
            f"opt.lefdef_config.produce_routing = True\n"
            f"opt.lefdef_config.produce_special_routing = True\n"
            f"opt.lefdef_config.produce_cell_outlines = False\n"
            f"opt.lefdef_config.produce_placement_blockages = False\n"
            f"opt.lefdef_config.map_file = {str(pdk_root / 'libs.tech/klayout/tech/sg13g2.map')!r}\n"
            f"layout = pya.Layout()\n"
            f"layout.read({str(workdir / 'routed.def')!r}, opt)\n"
            f"cell_ly = pya.Layout()\n"
            f"cell_ly.read({str(cell_gds)!r})\n"
            f"for c in layout.each_cell():\n"
            f"    if c.name != {top!r} and cell_ly.has_cell(c.name):\n"
            f"        c.clear()\n"
            f"        c.copy_tree(cell_ly.cell(c.name))\n"
            f"layout.write({str(workdir / f'{top}.gds')!r})\n"
        )
        steps["export_gds"] = run_timed(["klayout", "-b", "-r", str(gds_py)], workdir, workdir / "08_gds.log", env)
    else:
        magic_env = env.copy()
        magic_env["PDK_ROOT"] = str(pdk_root.parent)
        magicrc = pdk_root / "libs.tech/magic/sky130A.magicrc"
        mag_gds = workdir / "stream_gds.tcl"
        mag_gds.write_text(
            "drc off\n"
            f"lef read {tech_lef}\n"
            f"lef read {cell_lef}\n"
            f"def read {workdir}/routed.def\n"
            f"load {top}\n"
            "gds readonly true\n"
            "gds rescale false\n"
            f"gds read {cell_gds}\n"
            f"load {top}\n"
            f"gds write {workdir}/{top}.gds\n"
            "quit -noprompt\n"
        )
        steps["export_gds"] = run_timed(
            ["magic", "-dnull", "-noconsole", "-rcfile", str(magicrc), str(mag_gds)],
            workdir, workdir / "08_gds.log", magic_env,
        )

    rtl_to_gds_s = round(
        sum(steps[k]["wall_s"] for k in ("lint", "synth", "floorplan", "place", "cts_resize", "route", "export_gds")),
        3,
    )

    steps["extract_ir"] = run_or(
        "07_rcx_ir",
        f"""
read_db {workdir}/06_routed.odb
read_liberty {lib_tt}
read_sdc {sdc_path}
define_process_corner -ext_model_index 0 X
extract_parasitics -ext_model_file {rcx_rules} -max_res 0 -coupling_threshold 0.1
write_spef {workdir}/routed.spef
read_spef {workdir}/routed.spef
set_propagated_clock [all_clocks]
set_pdnsim_net_voltage -net {vdd_net} -voltage {vdd_volts}
analyze_power_grid -net {vdd_net}
""",
    )

    sta_corners: dict[str, Any] = {}
    sta_3c_s = 0.0
    for cname, lp in (("ss", lib_ss), ("tt", lib_tt), ("ff", lib_ff)):
        sta_corners[cname] = run_opensta_corner(
            top, workdir / "routed.v", workdir / "routed.spef", sdc_path, lp, period, threads, workdir, cname, env
        )
        sta_3c_s += sta_corners[cname]["wall_s"]

    if pdk == "ihp-sg13g2":
        drc_res = run_ihp_klayout_drc(top, workdir / f"{top}.gds", pdk_root, threads, workdir, env)
        lvs_res = run_ihp_klayout_lvs(top, workdir / f"{top}.gds", workdir / "routed.pnl.v", pdk_root, threads, workdir, env)
        signoff_wall = drc_res["total_wall_s"] + lvs_res["wall_s"]
    else:
        mn = run_sky130_magic_netgen(top, workdir / f"{top}.gds", workdir / "routed.pnl.v", pdk_root, workdir, env)
        drc_res = {
            "total_wall_s": mn["magic_wall_s"],
            "peak_rss_mib": mn["magic_peak_rss_mib"],
            "drc_main_violations": mn["drc_main_violations"],
            "drc_ant_violations": mn["drc_ant_violations"],
        }
        lvs_res = {
            "passed": mn["lvs"]["passed"],
            "final_result": mn["lvs"]["final_result"],
            "wall_s": mn["netgen_wall_s"],
            "peak_rss_mib": mn["netgen_peak_rss_mib"],
        }
        signoff_wall = mn["magic_wall_s"] + mn["netgen_wall_s"]

    cec_res = run_yosys_cec(top, lib_tt, workdir / "mapped.v", workdir / "routed.v", workdir, env)

    e2e_wall_s = round(time.perf_counter() - t_e2e_0, 3)

    # Optional extra IHP 1.08V / 1.20V OpenSTA audit (NOT charged to E2E wall clock!)
    if lib_ss_108 and lib_tt_120:
        sta_corners["ss_1p08v_audit"] = run_opensta_corner(
            top, workdir / "routed.v", workdir / "routed.spef", sdc_path, lib_ss_108, period, threads, workdir, "ss_1p08v_audit", env
        )
        sta_corners["tt_1p20v_audit"] = run_opensta_corner(
            top, workdir / "routed.v", workdir / "routed.spef", sdc_path, lib_tt_120, period, threads, workdir, "tt_1p20v_audit", env
        )

    area_m = re.search(r"Design area\s+([0-9.]+)\s+u[m\^2]+\s+([0-9.]+)%\s+utilization", steps["route"]["stdout"])
    wl_um, vias = def_wirelength_and_vias(workdir / "routed.def")
    all_rss = [v["peak_rss_mib"] for v in steps.values() if isinstance(v, dict) and "peak_rss_mib" in v]
    all_rss.extend([drc_res.get("peak_rss_mib", 0.0), lvs_res.get("peak_rss_mib", 0.0)])

    return {
        "e2e_wall_s": e2e_wall_s,
        "rtl_to_gds_s": rtl_to_gds_s,
        "peak_rss_mib": max(all_rss, default=0.0),
        "design_area_um2": float(area_m.group(1)) if area_m else None,
        "utilization_pct": float(area_m.group(2)) if area_m else None,
        "routed_wirelength_um": wl_um,
        "routed_vias": vias,
        "drt_drc_bytes": (workdir / "drt.drc").stat().st_size if (workdir / "drt.drc").is_file() else -1,
        "stages_s": {
            "lint": steps["lint"]["wall_s"],
            "synth": steps["synth"]["wall_s"],
            "fp_place_cts_resize": round(
                steps["floorplan"]["wall_s"] + steps["place"]["wall_s"] + steps["cts_resize"]["wall_s"], 3
            ),
            "route_and_antenna": steps["route"]["wall_s"],
            "export_gds": steps["export_gds"]["wall_s"],
            "extract_and_ir": steps["extract_ir"]["wall_s"],
            "sta_3c": round(sta_3c_s, 3),
            "drc_and_antenna": drc_res["total_wall_s"],
            "lvs": lvs_res["wall_s"],
            "cec": cec_res["wall_s"],
            "signoff_total": round(signoff_wall, 3),
        },
        "opensta": sta_corners,
        "lint_rc": steps["lint"]["rc"],
        "signoff": {"drc": drc_res, "lvs": lvs_res, "cec": cec_res},
        "pdk_sha256": {
            "tech_lef": sha256_file(tech_lef),
            "cell_lef": sha256_file(cell_lef),
            "cell_gds": sha256_file(cell_gds),
            "lib_tt": sha256_file(lib_tt),
            "lib_ss": sha256_file(lib_ss),
        },
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--designs",
        nargs="+",
        default=["ihp_sha256_core", "ihp_picorv32_top", "ihp_aes_core", "sky130_sha256_core"],
    )
    ap.add_argument("--config-dir", type=pathlib.Path, default=ROOT / ".work/bench-runs")
    ap.add_argument("--out-dir", type=pathlib.Path, required=True)
    ap.add_argument("--threads", type=int, default=12)
    ap.add_argument("--skip-oss", action="store_true")
    ap.add_argument("--skip-rusteda", action="store_true")
    args = ap.parse_args()

    env = build_env()
    rusteda_bin = ROOT / ".work/target/RustEDA/release/rusteda"
    if not rusteda_bin.is_file():
        raise FileNotFoundError(f"Build RustEDA first: missing {rusteda_bin}")
    openroad_bin = discover_openroad()

    args.config_dir = args.config_dir.resolve()
    args.out_dir = args.out_dir.resolve()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    report: dict[str, Any] = {
        "schema": "rusteda.apple-m6-same-host-benchmark.v2",
        "threads": args.threads,
        "provenance": collect_provenance(rusteda_bin, openroad_bin, env),
        "designs": {},
    }

    for key in args.designs:
        if not re.fullmatch(r"[A-Za-z0-9_-]+", key):
            raise ValueError(f"unsafe design key {key!r}: only [A-Za-z0-9_-]+ allowed")
        cfg_path = (args.config_dir / f"{key}.design.json").resolve()
        if not cfg_path.is_relative_to(args.config_dir):
            raise ValueError(f"config path escapes --config-dir: {cfg_path}")
        cfg = json.loads(cfg_path.read_text())
        pdk_root = discover_ihp_pdk(cfg) if cfg["pdk"] == "ihp-sg13g2" else discover_sky130_pdk(cfg)
        entry: dict[str, Any] = {"pdk": cfg["pdk"], "pdk_root_resolved": str(pdk_root)}
        if not args.skip_rusteda:
            print(f"=== [{key}] Running RustEDA (auto + cpu + referee audit) ===", flush=True)
            entry["rusteda"] = run_rusteda_design(key, cfg_path, rusteda_bin, args.out_dir, args.threads, pdk_root, env)
        if not args.skip_oss:
            print(f"=== [{key}] Running Native Open-Source Stack (identical PDK/SDC/corners) ===", flush=True)
            entry["oss_native"] = run_oss_design(key, cfg_path, openroad_bin, args.out_dir, args.threads, pdk_root, env)
        if "rusteda" in entry and "oss_native" in entry:
            r_auto = entry["rusteda"]["auto"]["outer_wall_s"]
            r_cpu = entry["rusteda"]["cpu"]["outer_wall_s"]
            o_e2e = entry["oss_native"]["e2e_wall_s"]
            entry["speedups"] = {
                "e2e_auto": round(o_e2e / r_auto, 2) if r_auto > 0 else None,
                "e2e_cpu": round(o_e2e / r_cpu, 2) if r_cpu > 0 else None,
                "rtl_to_gds": round(entry["oss_native"]["rtl_to_gds_s"] / entry["rusteda"]["rtl_to_gds_s"], 2)
                if entry["rusteda"]["rtl_to_gds_s"] > 0
                else None,
            }
        report["designs"][key] = entry
        out_json = args.out_dir / "summary.json"
        out_json.write_text(json.dumps(report, indent=2) + "\n")
        print(f"=== [{key}] Saved checkpoint to {out_json} ===", flush=True)

    print(f"Done. Full receipt written to {args.out_dir / 'summary.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
