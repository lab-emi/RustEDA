#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Independent black-box Yosys + SymbiYosys (SBY) formal equivalence verifier.

Verifies both RustSys (RTL vs synthesized mapped.v) and RustROAD (mapped.v vs
post-PnR routed.v and powered.v, plus end-to-end RTL vs routed.v) using
external Yosys + SBY (smtbmc z3/yices and abc pdr) with zero self-grading and
zero equiv_simple/equiv_induct shortcuts.

Three complementary SBY proof formulations are supported:
  1. comb_miter:
     Pure combinational equivalence via Yosys `miter -equiv -flatten` + SBY
     `mode prove` (depth 1). Proves all 2^N input vectors.
  2. monolithic_pdr:
     Direct monolithic sequential miter (NO state cutting, NO equiv_make) with
     `clk2fflogic` + `multiclock on` + SBY `mode prove` (`abc pdr`). Proves
     unbounded temporal equivalence for all t >= 0 from reset/init while
     explicitly verifying clock-edge and async-reset polarities.
  3. transition_sby:
     Arbitrary-initial-state inductive transition-relation miter in SBY
     (`mode prove`, depth 1, `smtbmc z3`/`yices`). Cuts bijectively paired
     1-bit Yosys FF primitives (`$_DFF_*`, `$_DFFSR_*`) into shared free input
     variables (handling inverted-Q cells like `.Q_N` cleanly) and proves via
     SBY that every primary output, next-state D, normalized clock edge,
     async clear, and async set matches for all (inputs, arbitrary_state).

Every run requires zero silent drops: unmatched state elements fail or report
`unverified`, never `passed`.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import fnmatch
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Any


# Canonical 1-bit Yosys FF primitive decoding after `dffunmap; simplemap`.
# Maps cell type -> (clk_pol, rst_pol, rst_val, set_pol) where pol is 'P'/'N'/None
# and rst_val is 0/1/None (for single-reset DFFs; DFFSR has both rst_pol and set_pol).
DFF_SPECS: dict[str, tuple[str, str | None, int | None, str | None]] = {
    "$_DFF_P_": ("P", None, None, None),
    "$_DFF_N_": ("N", None, None, None),
    "$_DFF_PP0_": ("P", "P", 0, None),
    "$_DFF_PP1_": ("P", "P", 1, None),
    "$_DFF_PN0_": ("P", "N", 0, None),
    "$_DFF_PN1_": ("P", "N", 1, None),
    "$_DFF_NP0_": ("N", "P", 0, None),
    "$_DFF_NP1_": ("N", "P", 1, None),
    "$_DFF_NN0_": ("N", "N", 0, None),
    "$_DFF_NN1_": ("N", "N", 1, None),
    # $_DFFSR_<CLK><SET><RST>_
    "$_DFFSR_PPP_": ("P", "P", None, "P"),
    "$_DFFSR_PPN_": ("P", "N", None, "P"),
    "$_DFFSR_PNP_": ("P", "P", None, "N"),
    "$_DFFSR_PNN_": ("P", "N", None, "N"),
    "$_DFFSR_NPP_": ("N", "P", None, "P"),
    "$_DFFSR_NPN_": ("N", "N", None, "P"),
    "$_DFFSR_NNP_": ("N", "P", None, "N"),
    "$_DFFSR_NNN_": ("N", "N", None, "N"),
}

# Level-sensitive latches (if any occur in a design).
DLATCH_SPECS: dict[str, tuple[str, str | None, int | None, str | None]] = {
    "$_DLATCH_P_": ("P", None, None, None),
    "$_DLATCH_N_": ("N", None, None, None),
    "$_DLATCH_PP0_": ("P", "P", 0, None),
    "$_DLATCH_PP1_": ("P", "P", 1, None),
    "$_DLATCH_PN0_": ("P", "N", 0, None),
    "$_DLATCH_PN1_": ("P", "N", 1, None),
    "$_DLATCH_NP0_": ("N", "P", 0, None),
    "$_DLATCH_NP1_": ("N", "P", 1, None),
    "$_DLATCH_NN0_": ("N", "N", 0, None),
    "$_DLATCH_NN1_": ("N", "N", 1, None),
    "$_DLATCHSR_PPP_": ("P", "P", None, "P"),
    "$_DLATCHSR_PPN_": ("P", "N", None, "P"),
    "$_DLATCHSR_PNP_": ("P", "P", None, "N"),
    "$_DLATCHSR_PNN_": ("P", "N", None, "N"),
    "$_DLATCHSR_NPP_": ("N", "P", None, "P"),
    "$_DLATCHSR_NPN_": ("N", "N", None, "P"),
    "$_DLATCHSR_NNP_": ("N", "P", None, "N"),
    "$_DLATCHSR_NNN_": ("N", "N", None, "N"),
}

ALL_STATE_CELLS = set(DFF_SPECS) | set(DLATCH_SPECS)

INSTANCE_RE = re.compile(r"^(\s*)(\S+)\s+(\S+)\s+\((.*)\);\s*$")
CONN_RE = re.compile(r"\.(\w+)\(([^()]*)\)")


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def yquote(path: Path | str) -> str:
    s = str(path).replace("\\", "\\\\").replace('"', '\\"')
    return f'"{s}"'


def verilog_ident(name: str) -> str:
    if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_$]*", name):
        return name
    return "\\" + name + " "


def clean_net_name(name: str) -> str:
    """Normalize escaped/hierarchical net names for state-bit pairing."""
    s = name.strip()
    if s.startswith("\\"):
        s = s[1:]
    return s.strip()


def run_cmd(
    cmd: list[str],
    *,
    cwd: Path | None = None,
    timeout: int = 120,
    env: dict[str, str] | None = None,
) -> tuple[int, str, str, float]:
    t0 = time.monotonic()
    p = subprocess.run(
        cmd,
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    return p.returncode, p.stdout, p.stderr, round(time.monotonic() - t0, 3)


def make_env() -> dict[str, str]:
    env = os.environ.copy()
    extra = []
    for candidate in ("/opt/homebrew/bin", str(Path.home() / "bin")):
        if Path(candidate).is_dir():
            extra.append(candidate)
    if extra:
        env["PATH"] = os.pathsep.join(extra) + os.pathsep + env.get("PATH", "")
    # If a local venv has `click` (needed by Homebrew `yosys-witness` when dumping CEX traces),
    # expose its site-packages via PYTHONPATH without hardcoding any user path.
    repo_root = Path(__file__).resolve().parents[1]
    for sp in sorted((repo_root / ".work").glob("*-venv/lib/python*/site-packages")):
        if (sp / "click").is_dir():
            cur = env.get("PYTHONPATH", "")
            env["PYTHONPATH"] = f"{sp}{os.pathsep}{cur}" if cur else str(sp)
            break
    return env


def detect_tools(env: dict[str, str]) -> dict[str, dict[str, str]]:
    out: dict[str, dict[str, str]] = {}
    version_flags = {
        "yosys": ["-V"],
        "sby": ["--version"],
        "z3": ["--version"],
        "yices-smt2": ["--version"],
        "yosys-abc": ["-c", "version"],
        "sv2v": ["--version"],
    }
    for name, flags in version_flags.items():
        exe = shutil.which(name, path=env.get("PATH"))
        if not exe:
            out[name] = {"available": "false"}
            continue
        rc, stdout, stderr, _ = run_cmd([exe, *flags], env=env, timeout=15)
        lines = (stdout.strip() or stderr.strip()).splitlines()
        ver = lines[0] if lines else "unknown"
        if name == "sby":
            # A broken Python installation can emit a traceback even on --version.
            ver = next(
                (line.strip() for line in lines if re.match(r"(?i)^\s*(?:sby\s+)?v?\d+\.", line)),
                "unknown",
            ) if rc == 0 else "unknown"
        out[name] = {"available": "true", "path": exe, "version": ver, "rc": str(rc)}
    return out


# ---------------------------------------------------------------------------
# Powered netlist -> LEF-checked unpowered view (no silent rail shorts!)
# ---------------------------------------------------------------------------

def parse_lef_pins(lef_paths: list[Path]) -> dict[str, dict[str, dict[str, str | None]]]:
    pins: dict[str, dict[str, dict[str, str | None]]] = {}
    for path in lef_paths:
        macro = pin = None
        for line in path.read_text(errors="replace").splitlines():
            words = line.split()
            if not words:
                continue
            if words[0] == "MACRO" and len(words) > 1:
                macro, pin = words[1], None
                pins.setdefault(macro, {})
            elif macro and words[0] == "PIN" and len(words) > 1:
                pin = words[1]
                pins[macro][pin] = {"direction": None, "use": None}
            elif macro and pin and words[0] == "DIRECTION" and len(words) > 1:
                pins[macro][pin]["direction"] = " ".join(w for w in words[1:] if w != ";")
            elif macro and pin and words[0] == "USE" and len(words) > 1:
                pins[macro][pin]["use"] = words[1].rstrip(";")
            elif words[0] == "END" and len(words) > 1:
                if pin and words[1] == pin:
                    pin = None
                elif macro and words[1] == macro:
                    macro = pin = None
    return pins


def strip_powered_netlist(
    powered_v: Path,
    out_v: Path,
    lef_pins: dict[str, dict[str, dict[str, str | None]]],
    supply_ports: tuple[str, str],
) -> dict[str, Any]:
    """Convert a powered netlist into an unpowered gate view using LEF pin USE metadata.

    - Any signal pin (USE not POWER/GROUND) tied to power/ground becomes 1'b1 / 1'b0.
    - Only LEF-verified zero-output physical-only cells (fillers/taps/decaps/diodes) are removed.
    - Only LEF-verified POWER/GROUND pins and supply port declarations are removed.
    """
    pwr, gnd = supply_ports
    pwr_names = {pwr, "VDD", "VPWR"}
    gnd_names = {gnd, "VSS", "VGND"}
    all_supply = pwr_names | gnd_names
    const_map = {n: "1'b1" for n in pwr_names} | {n: "1'b0" for n in gnd_names}
    text = powered_v.read_text()
    lines_out: list[str] = []
    removed_phys: dict[str, int] = defaultdict(int)
    rail_tied_signals: list[str] = []
    pg_polarity_errors: list[str] = []
    pg_conns_dropped = 0
    ports_removed: list[str] = []

    supply_alt = "|".join(re.escape(sp) for sp in sorted(all_supply))
    supply_decl_re = re.compile(
        rf"(?:inout|input|output)?\s*(?:wire\s+)?(?:{supply_alt})\s*[,;]?"
    )

    for line in text.splitlines(keepends=True):
        m = INSTANCE_RE.match(line)
        if m:
            indent, master, inst, body = m.groups()
            mpins = lef_pins.get(master)
            if mpins is not None:
                has_output = any(
                    (d.get("direction") or "").startswith("OUTPUT")
                    and (d.get("use") not in ("POWER", "GROUND"))
                    for d in mpins.values()
                )
                conns = CONN_RE.findall(body)
                for p, sig in conns:
                    s = sig.strip()
                    pinfo = mpins.get(p) or {}
                    use = pinfo.get("use")
                    if use == "POWER" and s not in pwr_names:
                        pg_polarity_errors.append(f"{inst}/{p}(POWER)={s}")
                    elif use == "GROUND" and s not in gnd_names:
                        pg_polarity_errors.append(f"{inst}/{p}(GROUND)={s}")
                if not has_output:
                    removed_phys[master] += 1
                    continue
                kept = []
                for p, sig in conns:
                    s = sig.strip()
                    pinfo = mpins.get(p) or {}
                    if pinfo.get("use") in ("POWER", "GROUND"):
                        pg_conns_dropped += 1
                        continue
                    if s in const_map:
                        rail_tied_signals.append(f"{inst}/{p}={s}")
                        s = const_map[s]
                    elif s.startswith("\\") and " " not in s:
                        s = s + " "
                    kept.append((p, s))
                lines_out.append(
                    f"{indent}{master} {inst} ("
                    + ", ".join(f".{p}({s})" for p, s in kept)
                    + ");\n"
                )
                continue
        # Remove supply port declarations in ANSI or non-ANSI headers.
        stripped = line.strip()
        if supply_decl_re.fullmatch(stripped):
            for sp in sorted(all_supply):
                if re.search(rf"\b{re.escape(sp)}\b", stripped):
                    ports_removed.append(sp)
            continue
        # Also handle inline `, VPWR, VGND` in port lists
        new_line = line
        for sp in sorted(all_supply):
            if re.search(rf"\b{re.escape(sp)}\b", new_line) and ("module " in new_line or "inout " in new_line):
                new_line = re.sub(rf",\s*\b{re.escape(sp)}\b", "", new_line)
                new_line = re.sub(rf"\b{re.escape(sp)}\b\s*,\s*", "", new_line)
                if new_line != line:
                    ports_removed.append(sp)
        lines_out.append(new_line)

    if pg_polarity_errors:
        raise ValueError(
            f"PG pin polarity mismatch in {powered_v}: {pg_polarity_errors[:10]}"
        )

    out_text = "".join(lines_out)
    out_text = re.sub(r",(\s*\n\s*\);)", r"\1", out_text)
    out_v.write_text(out_text)
    return {
        "physical_only_removed": dict(sorted(removed_phys.items())),
        "pg_conns_dropped": pg_conns_dropped,
        "rail_tied_signals": rail_tied_signals,
        "ports_removed": sorted(set(ports_removed)),
    }


# ---------------------------------------------------------------------------
# Gold RTL preparation (Yosys native SV or sv2v -> Verilog)
# ---------------------------------------------------------------------------

def prepare_gold_rtl(
    rtl_files: list[Path],
    top: str,
    work_dir: Path,
    env: dict[str, str],
    *,
    include_dirs: list[Path] | None = None,
    defines: list[str] | None = None,
) -> tuple[Path, str]:
    gold_v = work_dir / "gold_rtl.v"
    inc_flags = [f"-I{d}" for d in (include_dirs or [])]
    def_flags = [f"-D{d}" for d in (defines or [])]
    has_sv = any(p.suffix.lower() == ".sv" for p in rtl_files)

    # Try native Yosys first if plain Verilog; for SV-2017 try Yosys, fall back to sv2v.
    if not has_sv and not inc_flags and not def_flags:
        probe_ys = work_dir / "probe_gold.ys"
        probe_ys.write_text(
            "".join(f"read_verilog -sv {yquote(p)}\n" for p in rtl_files)
            + f"hierarchy -check -top {top}\n"
        )
        rc, _, _, _ = run_cmd(["yosys", "-q", "-s", str(probe_ys)], cwd=work_dir, env=env, timeout=60)
        if rc == 0:
            gold_v.write_text("\n".join(p.read_text() for p in rtl_files) + "\n")
            return gold_v, "yosys"

    # Use sv2v for SV-2017 or when native Yosys frontend declines SV syntax.
    cmd = ["sv2v", *inc_flags, *def_flags, *[str(p) for p in rtl_files]]
    rc, stdout, stderr, _ = run_cmd(cmd, cwd=work_dir, env=env, timeout=60)
    if rc == 0 and stdout.strip():
        gold_v.write_text(stdout)
        return gold_v, "sv2v+yosys"

    # Fallback: concatenate directly if sv2v failed on a plain-Verilog idiom.
    gold_v.write_text("\n".join(p.read_text() for p in rtl_files) + "\n")
    return gold_v, "yosys_direct"


# ---------------------------------------------------------------------------
# Yosys JSON elaboration to canonical 1-bit FF / combinational gate netlist
# ---------------------------------------------------------------------------

def elaborate_to_json(
    *,
    is_gate: bool,
    verilog_files: list[Path],
    top: str,
    lib_path: Path | None,
    extra_models: list[Path] | None,
    out_json: Path,
    work_dir: Path,
    label: str,
    env: dict[str, str],
) -> dict[str, Any]:
    ys = work_dir / f"elab_{label}.ys"
    lines = []
    if is_gate and lib_path is not None:
        lines.append(
            f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(lib_path)}"
        )
    for em in (extra_models or []):
        lines.append(f"read_verilog -sv {yquote(em)}")
    for vf in verilog_files:
        lines.append(f"read_verilog -sv {yquote(vf)}")
    lines.append(f"hierarchy -check -top {top}")
    lines.append("proc")
    lines.append("flatten")
    if not is_gate or extra_models:
        lines.append("memory_collect; memory_map")
    lines.append("opt_expr -keepdc")
    lines.append("opt_dff -keepdc")
    lines.append("dffunmap")
    lines.append("opt_clean")
    lines.append("simplemap")
    lines.append("opt_expr -keepdc")
    lines.append("opt_merge")
    lines.append("opt_clean")
    lines.append(f"write_json {yquote(out_json)}")
    ys.write_text("\n".join(lines) + "\n")
    rc, stdout, stderr, _ = run_cmd(["yosys", "-q", "-s", str(ys)], cwd=work_dir, env=env, timeout=120)
    if rc != 0 or not out_json.is_file():
        raise RuntimeError(f"Yosys elaboration failed for {label} (rc={rc}): {(stderr or stdout)[-800:]}")
    return json.loads(out_json.read_text())


def _bit_name_map(
    mod: dict[str, Any],
    zero_based_Hint_names: set[str] | None = None,
) -> dict[int, list[str]]:
    """Map integer net bit ID -> sorted list of public hierarchical bit names."""
    bit_to_names: dict[int, list[str]] = defaultdict(list)
    for wname, winfo in mod.get("netnames", {}).items():
        if winfo.get("hide_name"):
            continue
        bits = winfo.get("bits", [])
        offset = int(winfo.get("offset", 0))
        upto = bool(winfo.get("upto", False))
        base = clean_net_name(wname)
        width = len(bits)
        rebase_zero = (
            width > 1
            and offset > 0
            and zero_based_Hint_names is not None
            and f"{base}[0]" in zero_based_Hint_names
            and f"{base}[{offset + width - 1}]" not in zero_based_Hint_names
        )
        for idx, b in enumerate(bits):
            if not isinstance(b, int):
                continue
            if width == 1:
                bit_to_names[b].append(base)
                bit_to_names[b].append(f"{base}[{offset}]")
            elif rebase_zero:
                zero_idx = (width - 1 - idx) if upto else idx
                bit_to_names[b].append(f"{base}[{zero_idx}]")
            else:
                bit_idx = (offset + width - 1 - idx) if upto else (offset + idx)
                bit_to_names[b].append(f"{base}[{bit_idx}]")
    # Deduplicate while preserving preference for non-auto names.
    out: dict[int, list[str]] = {}
    for b, names in bit_to_names.items():
        uniq = list(dict.fromkeys(names))
        uniq.sort(key=lambda n: (n.startswith("$"), "." not in n and "[" not in n, len(n), n))
        out[b] = uniq
    return out


def parse_gate_ff_pin_hints(verilog_files: list[Path]) -> dict[str, dict[str, str]]:
    """Extract cell instance -> {pin: net} hints from unflattened gate Verilog.

    When a dual-output FF cell (e.g., sg13g2_dfrbp_1) has fanout only on `.Q_N`
    and fanout 0 on `.Q`, Yosys `opt_clean` drops the dead `.Q` wire name even
    though the surviving FF cell still represents the `.Q` state bit. Preserving
    the unflattened `.Q`/`.Q_N` names provides a safe pairing hint (never trusted
    without full SBY proof of every D/CLK/CLR/SET/output obligation).
    """
    hints: dict[str, dict[str, str]] = {}
    for vf in verilog_files:
        for line in vf.read_text(errors="replace").splitlines():
            m = INSTANCE_RE.match(line)
            if not m:
                continue
            _, _, inst, body = m.groups()
            inst_clean = clean_net_name(inst)
            conns = {p: clean_net_name(sig) for p, sig in CONN_RE.findall(body)}
            if any(p in conns for p in ("Q", "Q_N", "QN")):
                hints[inst_clean] = conns
    return hints


def extract_state_elements(
    mod: dict[str, Any],
    gate_pin_hints: dict[str, dict[str, str]] | None = None,
    other_netnames: set[str] | None = None,
) -> tuple[list[dict[str, Any]], list[str]]:
    """Extract all 1-bit sequential state cells and check for unsupported state types."""
    bit_names = _bit_name_map(mod, other_netnames)
    # Build map: bit_id -> list of inverter outputs (`$_NOT_` / `$not`) driven by bit_id
    # so we can recognize inverted-Q flip-flops (e.g. sg13g2_dfrbp_1 .Q_N(\pc_q[7])).
    inv_outputs: dict[int, list[int]] = defaultdict(list)
    buf_outputs: dict[int, list[int]] = defaultdict(list)
    for cname, cell in mod.get("cells", {}).items():
        ctype = cell["type"]
        conns = cell.get("connections", {})
        if ctype in ("$_NOT_", "$not"):
            a = conns.get("A", [])
            y = conns.get("Y", [])
            if len(a) == 1 and len(y) == 1 and isinstance(a[0], int) and isinstance(y[0], int):
                inv_outputs[a[0]].append(y[0])
        elif ctype in ("$_BUF_", "$pos"):
            a = conns.get("A", [])
            y = conns.get("Y", [])
            if len(a) == 1 and len(y) == 1 and isinstance(a[0], int) and isinstance(y[0], int):
                buf_outputs[a[0]].append(y[0])

    state_elems: list[dict[str, Any]] = []
    unsupported: list[str] = []

    for cname, cell in sorted(mod.get("cells", {}).items()):
        ctype = cell["type"]
        if ctype in DFF_SPECS or ctype in DLATCH_SPECS:
            is_latch = ctype in DLATCH_SPECS
            clk_pol, rst_pol, rst_val, set_pol = (DLATCH_SPECS if is_latch else DFF_SPECS)[ctype]
            conns = cell["connections"]
            q_bit = conns["Q"][0]
            d_bit = conns["D"][0]
            c_bit = conns["E" if is_latch else "C"][0]
            r_bit = conns["R"][0] if rst_pol is not None else None
            s_bit = conns["S"][0] if set_pol is not None else None

            direct_names = list(bit_names.get(q_bit, [])) if isinstance(q_bit, int) else []
            for bb in buf_outputs.get(q_bit, []):
                for nm in bit_names.get(bb, []):
                    if nm not in direct_names:
                        direct_names.append(nm)
            inv_names: list[str] = []
            if isinstance(q_bit, int):
                for nb in inv_outputs.get(q_bit, []):
                    for nm in bit_names.get(nb, []):
                        if nm not in inv_names:
                            inv_names.append(nm)

            # Attach unflattened Verilog .Q / .Q_N hints for Liberty cells whose .Q had 0 fanout.
            if gate_pin_hints:
                pinst = _parent_cell_instance(cname)
                if pinst and pinst in gate_pin_hints:
                    hconns = gate_pin_hints[pinst]
                    q_hint = hconns.get("Q")
                    qn_hint = hconns.get("Q_N") or hconns.get("QN")
                    if q_hint and q_hint not in direct_names:
                        direct_names.append(q_hint)
                    if qn_hint and qn_hint not in inv_names:
                        inv_names.append(qn_hint)

            state_elems.append({
                "cell_name": cname,
                "cell_type": ctype,
                "kind": "latch" if is_latch else "dff",
                "clk_pol": clk_pol,
                "rst_pol": rst_pol,
                "rst_val": rst_val,
                "set_pol": set_pol,
                "q_bit": q_bit,
                "d_bit": d_bit,
                "c_bit": c_bit,
                "r_bit": r_bit,
                "s_bit": s_bit,
                "direct_names": direct_names,
                "inv_names": inv_names,
            })
        elif any(tok in ctype.upper() for tok in ("DFF", "LATCH", "MEM", "SDFF", "ADFF", "FF_")):
            unsupported.append(f"{cname}:{ctype}")

    return state_elems, unsupported


def _canonical_aliases(name: str) -> list[str]:
    """Generate canonical name aliases for cross-tool FF matching."""
    n = clean_net_name(name)
    out = [n]
    if n.endswith("[0]") and n.count("[") == 1:
        out.append(n[:-3])
    else:
        out.append(f"{n}[0]")
    if "/" in n:
        out.append(n.replace("/", "."))
    # Collapse anonymous Verilog generate block prefixes (e.g. genblk1.genblk1.foo -> foo)
    # because Yosys and RustSys differ in nested anonymous generate naming.
    collapsed = re.sub(r"(?:^|\.)genblk\d+\.", lambda m: "." if m.group(0).startswith(".") else "", n)
    while collapsed != re.sub(r"(?:^|\.)genblk\d+\.", lambda m: "." if m.group(0).startswith(".") else "", collapsed):
        collapsed = re.sub(r"(?:^|\.)genblk\d+\.", lambda m: "." if m.group(0).startswith(".") else "", collapsed)
    if collapsed != n:
        out.append(collapsed)
        if collapsed.endswith("[0]") and collapsed.count("[") == 1:
            out.append(collapsed[:-3])
        else:
            out.append(f"{collapsed}[0]")
    # RustSRAM macro replacement wraps an inferred RTL array `p.mem[i][b]` + read reg `p.q[b]`
    # inside macro instance `p.mem` exposing `p.mem.mem[i][b]` and `p.mem.q[b]`.
    sram_dup = re.sub(r"\.([A-Za-z_]\w*)\.\1\[", r".\1[", n)
    if sram_dup != n:
        out.append(sram_dup)
    sram_q = re.sub(r"\.[A-Za-z_]\w*\.q(\[\d+\])$", r".q\1", n)
    if sram_q != n:
        out.append(sram_q)
    return list(dict.fromkeys(out))


def _parent_cell_instance(cell_name: str) -> str | None:
    """Return parent standard-cell instance name for Yosys read_liberty flattened FFs."""
    m = re.match(r"^\$flatten\\([^.]+)\.\$auto\$liberty\.cc:\d+:create_ff\$\d+$", cell_name)
    return m.group(1) if m else None


def pair_state_elements(
    gold_states: list[dict[str, Any]],
    gate_states: list[dict[str, Any]],
) -> tuple[
    list[tuple[list[tuple[dict[str, Any], int]], list[tuple[dict[str, Any], int]]]],
    list[dict[str, Any]],
    list[dict[str, Any]],
]:
    """Pair gold and gate 1-bit state elements into shared state groups.

    Each returned group is `([(gold_st, sigma_g), ...], [(gate_st, sigma_m), ...])`
    representing one abstract 1-bit state variable `sby_st_k`.
    A physical dual-output standard-cell FF (e.g. `sg13g2_dfrbp_1` with both `.Q`
    and `.Q_N`) expands in Yosys `read_liberty` into two complementary 1-bit FFs
    inside the exact same parent instance (`IQ` with sigma and `IQ_N` with 1-sigma).
    Both are attached to the same `sby_st_k` AND both have their `(clk, clr, set, d)`
    transitions explicitly verified by SBY.
    """
    alias_to_gate: dict[str, list[tuple[int, int, int]]] = defaultdict(list)
    for gi, gs in enumerate(gate_states):
        for nm in gs["direct_names"]:
            for al in _canonical_aliases(nm):
                alias_to_gate[al].append((gi, 0, 0))
        for nm in gs["inv_names"]:
            for al in _canonical_aliases(nm):
                alias_to_gate[al].append((gi, 1, 1))
        inst = _parent_cell_instance(gs["cell_name"])
        if inst:
            alias_to_gate[f"__inst__:{inst}:{gs['cell_type']}"].append((gi, 0, 2))
            alias_to_gate[f"__inst__:{inst}"].append((gi, 0, 3))

    used_gold: set[int] = set()
    used_gate: set[int] = set()
    # group_idx -> ([ (gold_st, sigma_g) ], [ (gate_st, sigma_m) ])
    groups: list[tuple[list[tuple[dict[str, Any], int]], list[tuple[dict[str, Any], int]]]] = []
    gate_inst_to_group: dict[str, tuple[int, int]] = {}
    gold_inst_to_group: dict[str, tuple[int, int]] = {}

    def record_pair(gi_gold: int, gi_gate: int, sigma_gate: int) -> None:
        g = gold_states[gi_gold]
        m = gate_states[gi_gate]
        gidx = len(groups)
        groups.append(([(g, 0)], [(m, sigma_gate)]))
        used_gold.add(gi_gold)
        used_gate.add(gi_gate)
        m_inst = _parent_cell_instance(m["cell_name"])
        if m_inst:
            gate_inst_to_group[m_inst] = (gidx, sigma_gate)
        g_inst = _parent_cell_instance(g["cell_name"])
        if g_inst:
            gold_inst_to_group[g_inst] = (gidx, 0)

    def try_pass(pass_kind: str) -> None:
        for gi_gold, g in enumerate(gold_states):
            if gi_gold in used_gold:
                continue
            candidates: list[tuple[int, int, int]] = []
            if pass_kind == "direct_exact":
                for nm in g["direct_names"]:
                    for al in _canonical_aliases(nm):
                        for gi_gate, sigma, prio in alias_to_gate.get(al, ()):
                            if prio == 0 and gi_gate not in used_gate and g["kind"] == gate_states[gi_gate]["kind"]:
                                candidates.append((prio, gi_gate, sigma))
            elif pass_kind == "inv_exact":
                for nm in g["direct_names"]:
                    for al in _canonical_aliases(nm):
                        for gi_gate, sigma, prio in alias_to_gate.get(al, ()):
                            if prio == 1 and gi_gate not in used_gate and g["kind"] == gate_states[gi_gate]["kind"]:
                                candidates.append((prio, gi_gate, sigma))
                for nm in g["inv_names"]:
                    for al in _canonical_aliases(nm):
                        for gi_gate, sigma, prio in alias_to_gate.get(al, ()):
                            if prio == 0 and gi_gate not in used_gate and g["kind"] == gate_states[gi_gate]["kind"]:
                                candidates.append((1, gi_gate, 1))
            elif pass_kind == "inst_exact":
                inst = _parent_cell_instance(g["cell_name"])
                if inst:
                    for key in (f"__inst__:{inst}:{g['cell_type']}", f"__inst__:{inst}"):
                        for gi_gate, sigma, prio in alias_to_gate.get(key, ()):
                            if gi_gate not in used_gate and g["kind"] == gate_states[gi_gate]["kind"]:
                                candidates.append((prio, gi_gate, sigma))
            if candidates:
                best_prio = min(c[0] for c in candidates)
                best = {gidx: sigma for prio, gidx, sigma in candidates if prio == best_prio}
                if len(best) == 1:
                    gidx, sigma = next(iter(best.items()))
                    record_pair(gi_gold, gidx, sigma)

    for pk in ("direct_exact", "inv_exact", "inst_exact"):
        try_pass(pk)

    # Attach complementary twin FFs (IQ_N) belonging to the exact same physical
    # Liberty dual-output FF instance (e.g., sg13g2_dfrbp_1 / sky130_fd_sc_hd__dfrbp_1).
    for gi_gate, m in enumerate(gate_states):
        if gi_gate in used_gate:
            continue
        inst = _parent_cell_instance(m["cell_name"])
        if inst and inst in gate_inst_to_group:
            grp_idx, base_sigma = gate_inst_to_group[inst]
            base_m = groups[grp_idx][1][0][0]
            if base_m["kind"] == m["kind"]:
                same_pol = (base_m["cell_type"] == m["cell_type"])
                groups[grp_idx][1].append((m, base_sigma if same_pol else (1 - base_sigma)))
                used_gate.add(gi_gate)

    for gi_gold, g in enumerate(gold_states):
        if gi_gold in used_gold:
            continue
        inst = _parent_cell_instance(g["cell_name"])
        if inst and inst in gold_inst_to_group:
            grp_idx, base_sigma = gold_inst_to_group[inst]
            base_g = groups[grp_idx][0][0][0]
            if base_g["kind"] == g["kind"]:
                same_pol = (base_g["cell_type"] == g["cell_type"])
                groups[grp_idx][0].append((g, base_sigma if same_pol else (1 - base_sigma)))
                used_gold.add(gi_gold)

    unmatched_gold = [g for i, g in enumerate(gold_states) if i not in used_gold]
    unmatched_gate = [g for i, g in enumerate(gate_states) if i not in used_gate]
    return groups, unmatched_gold, unmatched_gate


def _json_bit_expr(bit: Any, bit_to_wire: dict[int, str]) -> str:
    if isinstance(bit, int):
        return bit_to_wire[bit]
    s = str(bit)
    if s in ("0", "1", "x", "z"):
        return f"1'b{s}"
    raise ValueError(f"Unsupported Yosys JSON bit constant: {bit!r}")


def _emit_comb_cut_module(
    mod: dict[str, Any],
    mod_name: str,
    n_state_vars: int,
    cut_states: list[tuple[dict[str, Any], int, int, int]],
    # list of (state_elem, state_var_idx, obs_idx, sigma_for_this_side)
    dead_free_states: list[tuple[dict[str, Any], int]] | None = None,
    # list of (unmatched_gold_state_elem, dead_idx) -> driven by unconstrained free input sby_dead_{idx}!
) -> tuple[str, list[tuple[str, int]], list[tuple[str, int]]]:
    """Emit a pure-combinational Verilog module from Yosys JSON after cutting paired state cells.

    Each state variable `sby_st_{state_var_idx}` drives all state elements mapped to it
    (with optional inversion `sigma`), and each state element exposes its own
    `(clk_pos, async_clr, async_set, next_d)` as `sby_{clk,clr,set,d}_{obs_idx}` so
    even twin Q/Q_N FFs are independently checked by SBY!

    Any `dead_free_states` (unmatched gold FFs when gate has zero unmatched FFs) are
    replaced by unconstrained free primary inputs `sby_dead_{idx}`: SBY can only pass
    if those gold FFs have strictly zero observable effect on any output or live FF.
    """
    dead_free_states = dead_free_states or []
    cut_cell_names = {st["cell_name"] for st, _, _, _ in cut_states} | {st["cell_name"] for st, _ in dead_free_states}
    ports = mod["ports"]
    orig_inputs: list[tuple[str, int]] = []
    orig_outputs: list[tuple[str, int]] = []
    bit_to_wire: dict[int, str] = {}

    # Collect every integer bit ID referenced in the module.
    all_bits: set[int] = set()
    for pinfo in ports.values():
        for b in pinfo["bits"]:
            if isinstance(b, int):
                all_bits.add(b)
    for cname, cell in mod.get("cells", {}).items():
        for blist in cell.get("connections", {}).values():
            for b in blist:
                if isinstance(b, int):
                    all_bits.add(b)

    for b in sorted(all_bits):
        bit_to_wire[b] = f"w_{b}"

    port_decls: list[str] = []
    body: list[str] = []

    for pname, pinfo in sorted(ports.items()):
        w = len(pinfo["bits"])
        pdir = pinfo["direction"]
        if pdir == "input":
            orig_inputs.append((pname, w))
            decl = f"input wire [{w-1}:0] {verilog_ident(pname)}" if w > 1 else f"input wire {verilog_ident(pname)}"
            port_decls.append(decl)
        elif pdir == "output":
            orig_outputs.append((pname, w))
            decl = f"output wire [{w-1}:0] {verilog_ident(pname)}" if w > 1 else f"output wire {verilog_ident(pname)}"
            port_decls.append(decl)
        else:
            raise ValueError(f"Unsupported port direction {pdir!r} on {pname}")

    for sv_idx in range(n_state_vars):
        port_decls.append(f"input wire sby_st_{sv_idx}")
    for _, dead_idx in dead_free_states:
        port_decls.append(f"input wire sby_dead_{dead_idx}")
    for _, _, obs_idx, _ in cut_states:
        port_decls.append(f"output wire sby_clk_{obs_idx}")
        port_decls.append(f"output wire sby_clr_{obs_idx}")
        port_decls.append(f"output wire sby_set_{obs_idx}")
        port_decls.append(f"output wire sby_d_{obs_idx}")

    # Declare internal 1-bit wires.
    for b in sorted(all_bits):
        body.append(f"  wire w_{b};")

    # Connect primary inputs -> internal bits.
    for pname, pinfo in sorted(ports.items()):
        if pinfo["direction"] != "input":
            continue
        bits = pinfo["bits"]
        pid = verilog_ident(pname)
        if len(bits) == 1:
            if isinstance(bits[0], int):
                body.append(f"  assign w_{bits[0]} = {pid};")
        else:
            for idx, b in enumerate(bits):
                if isinstance(b, int):
                    body.append(f"  assign w_{b} = {pid}[{idx}];")

    # Connect dead/unmatched gold FFs to unconstrained free primary inputs (soundness check).
    for st, dead_idx in dead_free_states:
        q_bit = st["q_bit"]
        if isinstance(q_bit, int):
            body.append(f"  assign w_{q_bit} = sby_dead_{dead_idx};")

    # Connect cut state inputs -> FF Q bits, and FF control/data -> cut outputs.
    for st, sv_idx, obs_idx, sigma in cut_states:
        q_bit = st["q_bit"]
        if isinstance(q_bit, int):
            q_rhs = f"~sby_st_{sv_idx}" if sigma == 1 else f"sby_st_{sv_idx}"
            body.append(f"  assign w_{q_bit} = {q_rhs};")
        c_expr = _json_bit_expr(st["c_bit"], bit_to_wire)
        clk_pos = c_expr if st["clk_pol"] == "P" else f"(~({c_expr}))"
        d_expr = _json_bit_expr(st["d_bit"], bit_to_wire)
        next_d = f"(~({d_expr}))" if sigma == 1 else d_expr

        if st["set_pol"] is not None:
            # $_DFFSR_
            r_raw = _json_bit_expr(st["r_bit"], bit_to_wire)
            s_raw = _json_bit_expr(st["s_bit"], bit_to_wire)
            r_act = r_raw if st["rst_pol"] == "P" else f"(~({r_raw}))"
            s_act = s_raw if st["set_pol"] == "P" else f"(~({s_raw}))"
            clr_expr = s_act if sigma == 1 else r_act
            set_expr = r_act if sigma == 1 else s_act
        elif st["rst_pol"] is not None:
            r_raw = _json_bit_expr(st["r_bit"], bit_to_wire)
            r_act = r_raw if st["rst_pol"] == "P" else f"(~({r_raw}))"
            eff_val = (1 - st["rst_val"]) if sigma == 1 else st["rst_val"]
            if eff_val == 0:
                clr_expr, set_expr = r_act, "1'b0"
            else:
                clr_expr, set_expr = "1'b0", r_act
        else:
            clr_expr, set_expr = "1'b0", "1'b0"

        body.append(f"  assign sby_clk_{obs_idx} = {clk_pos};")
        body.append(f"  assign sby_clr_{obs_idx} = {clr_expr};")
        body.append(f"  assign sby_set_{obs_idx} = {set_expr};")
        body.append(f"  assign sby_d_{obs_idx} = {next_d};")

    # Emit all remaining combinational gate primitives.
    for cname, cell in sorted(mod.get("cells", {}).items()):
        if cname in cut_cell_names:
            continue
        ctype = cell["type"]
        conns = cell["connections"]
        def b1(p: str) -> str:
            return _json_bit_expr(conns[p][0], bit_to_wire)

        if ctype == "$_BUF_":
            body.append(f"  assign {b1('Y')} = {b1('A')};")
        elif ctype == "$_NOT_":
            body.append(f"  assign {b1('Y')} = ~{b1('A')};")
        elif ctype == "$_AND_":
            body.append(f"  assign {b1('Y')} = {b1('A')} & {b1('B')};")
        elif ctype == "$_NAND_":
            body.append(f"  assign {b1('Y')} = ~({b1('A')} & {b1('B')});")
        elif ctype == "$_OR_":
            body.append(f"  assign {b1('Y')} = {b1('A')} | {b1('B')};")
        elif ctype == "$_NOR_":
            body.append(f"  assign {b1('Y')} = ~({b1('A')} | {b1('B')});")
        elif ctype == "$_XOR_":
            body.append(f"  assign {b1('Y')} = {b1('A')} ^ {b1('B')};")
        elif ctype == "$_XNOR_":
            body.append(f"  assign {b1('Y')} = ~({b1('A')} ^ {b1('B')});")
        elif ctype == "$_ANDNOT_":
            body.append(f"  assign {b1('Y')} = {b1('A')} & (~{b1('B')});")
        elif ctype == "$_ORNOT_":
            body.append(f"  assign {b1('Y')} = {b1('A')} | (~{b1('B')});")
        elif ctype == "$_MUX_":
            body.append(f"  assign {b1('Y')} = {b1('S')} ? {b1('B')} : {b1('A')};")
        elif ctype == "$_NMUX_":
            body.append(f"  assign {b1('Y')} = ~({b1('S')} ? {b1('B')} : {b1('A')});")
        elif ctype == "$_AOI3_":
            body.append(f"  assign {b1('Y')} = ~( ({b1('A')} & {b1('B')}) | {b1('C')} );")
        elif ctype == "$_OAI3_":
            body.append(f"  assign {b1('Y')} = ~( ({b1('A')} | {b1('B')}) & {b1('C')} );")
        elif ctype == "$_AOI4_":
            body.append(f"  assign {b1('Y')} = ~( ({b1('A')} & {b1('B')}) | ({b1('C')} & {b1('D')}) );")
        elif ctype == "$_OAI4_":
            body.append(f"  assign {b1('Y')} = ~( ({b1('A')} | {b1('B')}) & ({b1('C')} | {b1('D')}) );")
        elif ctype == "$_MUX4_":
            body.append(
                f"  assign {b1('Y')} = {b1('T')} ? ({b1('S')} ? {b1('D')} : {b1('C')}) : ({b1('S')} ? {b1('B')} : {b1('A')});"
            )
        elif ctype == "$_MUX8_":
            body.append(
                f"  assign {b1('Y')} = {b1('U')} ? ({b1('T')} ? ({b1('S')} ? {b1('H')} : {b1('G')}) : ({b1('S')} ? {b1('F')} : {b1('E')})) : "
                f"({b1('T')} ? ({b1('S')} ? {b1('D')} : {b1('C')}) : ({b1('S')} ? {b1('B')} : {b1('A')}));"
            )
        elif ctype == "$_MUX16_":
            def m8(s, t, u, a, b, c, d, e, f, g, h):
                return f"({u} ? ({t} ? ({s} ? {h} : {g}) : ({s} ? {f} : {e})) : ({t} ? ({s} ? {d} : {c}) : ({s} ? {b} : {a})))"
            lo = m8(b1("S"), b1("T"), b1("U"), b1("A"), b1("B"), b1("C"), b1("D"), b1("E"), b1("F"), b1("G"), b1("H"))
            hi = m8(b1("S"), b1("T"), b1("U"), b1("I"), b1("J"), b1("K"), b1("L"), b1("M"), b1("N"), b1("O"), b1("P"))
            body.append(f"  assign {b1('Y')} = {b1('V')} ? {hi} : {lo};")
        elif ctype in ("$add", "$sub", "$mul", "$eq", "$ne", "$eqx", "$nex", "$lt", "$le", "$gt", "$ge",
                       "$shl", "$shr", "$sshl", "$sshr", "$shift", "$shiftx", "$neg", "$div", "$mod"):
            # Fallback: instantiate Yosys cell directly? Better: techmap before simplemap eliminates all coarse ops!
            raise ValueError(f"Unexpected coarse cell {ctype} in {mod_name}; run techmap before simplemap")
        elif ctype == "$_TBUF_":
            body.append(f"  assign {b1('Y')} = {b1('E')} ? {b1('A')} : 1'bz;")
        elif ctype == "$scopeinfo":
            continue  # Yosys flatten hierarchy debug metadata cell (zero ports)
        else:
            raise ValueError(f"Unsupported gate cell type {ctype} ({cname}) in {mod_name}")

    # Connect internal bits -> primary outputs.
    for pname, pinfo in sorted(ports.items()):
        if pinfo["direction"] != "output":
            continue
        bits = pinfo["bits"]
        pid = verilog_ident(pname)
        if len(bits) == 1:
            body.append(f"  assign {pid} = {_json_bit_expr(bits[0], bit_to_wire)};")
        else:
            exprs = [_json_bit_expr(b, bit_to_wire) for b in reversed(bits)]
            body.append(f"  assign {pid} = {{" + ", ".join(exprs) + "};")

    src = f"module {mod_name} (\n  " + ",\n  ".join(port_decls) + "\n);\n" + "\n".join(body) + "\nendmodule\n"
    return src, orig_inputs, orig_outputs


def elaborate_to_gate_json(
    *,
    is_gate: bool,
    verilog_files: list[Path],
    top: str,
    lib_path: Path | None,
    extra_models: list[Path] | None,
    out_json: Path,
    work_dir: Path,
    label: str,
    env: dict[str, str],
) -> dict[str, Any]:
    """Elaborate to pure 1-bit gate-level Yosys primitives (`techmap; simplemap`)."""
    ys = work_dir / f"elab_gate_{label}.ys"
    lines = []
    if is_gate and lib_path is not None:
        lines.append(
            f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(lib_path)}"
        )
    for em in (extra_models or []):
        lines.append(f"read_verilog -sv {yquote(em)}")
    for vf in verilog_files:
        lines.append(f"read_verilog -sv {yquote(vf)}")
    lines.append(f"hierarchy -check -top {top}")
    lines.append("proc")
    lines.append("flatten")
    if not is_gate or extra_models:
        lines.append("memory_collect; memory_map")
    lines.append("opt_expr -keepdc")
    lines.append("opt_dff -keepdc")
    lines.append("dffunmap")
    lines.append("opt_clean")
    lines.append("techmap")
    lines.append("opt_expr -keepdc")
    lines.append("opt_dff -keepdc")
    lines.append("dffunmap")
    lines.append("opt_clean")
    lines.append("simplemap")
    lines.append("opt_expr -keepdc")
    lines.append("opt_merge")
    lines.append("opt_clean")
    lines.append(f"write_json {yquote(out_json)}")
    ys.write_text("\n".join(lines) + "\n")
    rc, stdout, stderr, _ = run_cmd(["yosys", "-q", "-s", str(ys)], cwd=work_dir, env=env, timeout=180)
    if rc != 0 or not out_json.is_file():
        raise RuntimeError(f"Yosys gate elaboration failed for {label} (rc={rc}): {(stderr or stdout)[-800:]}")
    return json.loads(out_json.read_text())


# ---------------------------------------------------------------------------
# Proof Runners (Formulations 1, 2, 3)
# ---------------------------------------------------------------------------

def parse_sby_result(rc: int, stdout: str, stderr: str) -> tuple[str, str]:
    out = stdout + "\n" + stderr
    m = re.search(r"DONE \(([^)]+)\)", out)
    done_str = m.group(1) if m else f"rc={rc}"
    if rc == 0 and "PASS" in done_str:
        return "passed", done_str
    if rc == 2 or "FAIL" in done_str or re.search(r"Status returned by engine.*: FAIL|returned FAIL", out):
        return "failed", done_str
    return "unverified", done_str


def run_comb_miter_sby(
    *,
    gold_files: list[Path],
    gate_files: list[Path],
    top: str,
    gold_lib: Path | None,
    gate_lib: Path | None,
    extra_models: list[Path] | None,
    work_dir: Path,
    env: dict[str, str],
    engine: str = "smtbmc z3",
    ignore_gold_x: bool = True,
    timeout: int = 120,
) -> dict[str, Any]:
    work_dir.mkdir(parents=True, exist_ok=True)
    gold_read = (
        f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(gold_lib)}\n"
        if gold_lib
        else ""
    )
    gate_read = (
        f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(gate_lib)}\n"
        if gate_lib
        else ""
    )
    extra_read = "".join(f"read_verilog -sv {yquote(m)}\n" for m in (extra_models or []))
    g_cmds = "".join(f"read_verilog -sv {yquote(p)}\n" for p in gold_files)
    m_cmds = "".join(f"read_verilog -sv {yquote(p)}\n" for p in gate_files)
    xflag = "-ignore_gold_x " if ignore_gold_x else ""
    xprop_line = "xprop -assume-def-inputs -formal\nopt_clean\n" if ignore_gold_x else ""

    sby_text = f"""[options]
mode prove
depth 1

[engines]
{engine}

[script]
{gold_read}{extra_read}{g_cmds}hierarchy -check -top {top}
proc; flatten; memory; opt_expr -keepdc; opt_clean
rename {top} gold
design -stash gold
design -reset

{gate_read}{extra_read}{m_cmds}hierarchy -check -top {top}
proc; flatten; memory; opt_expr -keepdc; opt_clean
rename {top} gate
design -stash gate
design -reset

design -copy-from gold -as gold gold
design -copy-from gate -as gate gate
miter -equiv -flatten {xflag}-make_assert gold gate miter
prep -top miter
{xprop_line}"""
    (work_dir / "check.sby").write_text(sby_text)
    rc, stdout, stderr, dt = run_cmd(["sby", "-f", "check.sby"], cwd=work_dir, env=env, timeout=timeout)
    status, done = parse_sby_result(rc, stdout, stderr)
    return {
        "method": "sby_comb_miter",
        "engine": engine,
        "status": status,
        "sby_done": done,
        "wall_s": dt,
        "ignore_gold_x": ignore_gold_x,
    }


def run_monolithic_pdr_sby(
    *,
    gold_files: list[Path],
    gate_files: list[Path],
    top: str,
    gold_lib: Path | None,
    gate_lib: Path | None,
    extra_models: list[Path] | None,
    reset_port: str | None,
    reset_active: int | None,
    clock_port: str | None,
    work_dir: Path,
    env: dict[str, str],
    engine: str = "abc pdr",
    depth: int = 20,
    timeout: int = 90,
) -> dict[str, Any]:
    """Pure monolithic temporal SBY proof (clk2fflogic + multiclock on, NO state cutting)."""
    work_dir.mkdir(parents=True, exist_ok=True)
    # Inspect top port list from gold.
    gold_read = (
        f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(gold_lib)}\n"
        if gold_lib
        else ""
    )
    gate_read = (
        f"read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch {yquote(gate_lib)}\n"
        if gate_lib
        else ""
    )
    extra_read = "".join(f"read_verilog -sv {yquote(m)}\n" for m in (extra_models or []))
    g_cmds = "".join(f"read_verilog -sv {yquote(p)}\n" for p in gold_files)
    m_cmds = "".join(f"read_verilog -sv {yquote(p)}\n" for p in gate_files)

    pjson = work_dir / "ports.json"
    pys = work_dir / "ports.ys"
    pys.write_text(f"{gold_read}{extra_read}{g_cmds}hierarchy -check -top {top}\nproc\nwrite_json {yquote(pjson)}\n")
    rc_p, _, err_p, _ = run_cmd(["yosys", "-q", "-s", str(pys)], cwd=work_dir, env=env, timeout=60)
    if rc_p != 0:
        return {"method": "sby_monolithic_pdr", "engine": engine, "status": "unverified", "error": err_p[-400:]}
    ports = json.loads(pjson.read_text())["modules"][top]["ports"]
    ins = [(n, len(d["bits"])) for n, d in sorted(ports.items()) if d["direction"] == "input"]
    outs = [(n, len(d["bits"])) for n, d in sorted(ports.items()) if d["direction"] == "output"]

    # Build formal miter module.
    mlines = ["module miter("]
    mlines.append(",\n".join(
        f"  input wire [{w-1}:0] {verilog_ident(n)}" if w > 1 else f"  input wire {verilog_ident(n)}"
        for n, w in ins
    ))
    mlines.append(");")
    for n, w in outs:
        rng = f"[{w-1}:0] " if w > 1 else ""
        mlines.append(f"  wire {rng}g_{n}, m_{n};")
    conn_g = ", ".join([f".{verilog_ident(n)}({verilog_ident(n)})" for n, _ in ins] + [f".{verilog_ident(n)}(g_{n})" for n, _ in outs])
    conn_m = ", ".join([f".{verilog_ident(n)}({verilog_ident(n)})" for n, _ in ins] + [f".{verilog_ident(n)}(m_{n})" for n, _ in outs])
    mlines.append(f"  gold_top u_gold({conn_g});")
    mlines.append(f"  gate_top u_gate({conn_m});")

    use_zero_init = False
    if reset_port and reset_active is not None:
        # Hold reset active for 3 global ticks (clk: 0 -> 1 -> 0) so async reset,
        # posedge sync reset, and negedge sync reset all initialize cleanly.
        mlines.append("  reg [1:0] init_cnt = 2'd0;")
        mlines.append("  always @($global_clock) begin")
        mlines.append("    if (init_cnt < 2'd3) begin")
        mlines.append(f"      assume({verilog_ident(reset_port)} == 1'b{reset_active});")
        if clock_port:
            mlines.append(f"      assume({verilog_ident(clock_port)} == init_cnt[0]);")
        mlines.append("      init_cnt <= init_cnt + 2'd1;")
        mlines.append("    end")
        mlines.append("    if (init_cnt >= 2'd3) begin")
        for n, _ in outs:
            mlines.append(f"      assert(g_{n} == m_{n});")
        mlines.append("    end")
        mlines.append("  end")
    else:
        use_zero_init = True
        mlines.append("  always @($global_clock) begin")
        for n, _ in outs:
            mlines.append(f"    assert(g_{n} == m_{n});")
        mlines.append("  end")
    mlines.append("endmodule\n")
    (work_dir / "miter.sv").write_text("\n".join(mlines))

    zinit_cmd = "setundef -zero -init\n" if use_zero_init else ""
    sby_text = f"""[options]
mode prove
multiclock on
depth {depth}

[engines]
{engine}

[script]
{gold_read}{extra_read}{g_cmds}hierarchy -check -top {top}
proc; flatten; memory; opt_expr -keepdc; opt_dff -keepdc; opt_clean
{zinit_cmd}rename {top} gold_top
design -stash gold
design -reset

{gate_read}{extra_read}{m_cmds}hierarchy -check -top {top}
proc; flatten; memory; opt_expr -keepdc; opt_dff -keepdc; opt_clean
{zinit_cmd}rename {top} gate_top
design -stash gate
design -reset

design -copy-from gold -as gold_top gold_top
design -copy-from gate -as gate_top gate_top
read_verilog -formal miter.sv
prep -top miter
clk2fflogic

[files]
miter.sv
"""
    (work_dir / "check.sby").write_text(sby_text)
    try:
        rc, stdout, stderr, dt = run_cmd(["sby", "-f", "check.sby"], cwd=work_dir, env=env, timeout=timeout)
        status, done = parse_sby_result(rc, stdout, stderr)
    except subprocess.TimeoutExpired:
        status, done, dt = "unverified", f"TIMEOUT({timeout}s)", float(timeout)
    return {
        "method": "sby_monolithic_pdr",
        "engine": engine,
        "status": status,
        "sby_done": done,
        "wall_s": dt,
        "reset_init": f"{reset_port}=={reset_active}" if reset_port else "zero_init",
    }


def run_transition_cutpoint_sby(
    *,
    gold_files: list[Path],
    gate_files: list[Path],
    top: str,
    gold_lib: Path | None,
    gate_lib: Path | None,
    extra_models: list[Path] | None,
    work_dir: Path,
    env: dict[str, str],
    engine: str = "smtbmc yices",
    ignore_gold_x: bool = True,
    timeout: int = 180,
) -> dict[str, Any]:
    """Arbitrary-initial-state inductive transition-relation proof in Yosys + SBY.

    100% of equivalence obligations are proven by SBY (zero equiv_simple/equiv_induct).
    """
    work_dir.mkdir(parents=True, exist_ok=True)
    t0 = time.monotonic()
    gold_json = work_dir / "gold_gate.json"
    gate_json = work_dir / "gate_gate.json"
    try:
        g_data = elaborate_to_gate_json(
            is_gate=gold_lib is not None,
            verilog_files=gold_files,
            top=top,
            lib_path=gold_lib,
            extra_models=extra_models,
            out_json=gold_json,
            work_dir=work_dir,
            label="gold",
            env=env,
        )
        m_data = elaborate_to_gate_json(
            is_gate=gate_lib is not None,
            verilog_files=gate_files,
            top=top,
            lib_path=gate_lib,
            extra_models=extra_models,
            out_json=gate_json,
            work_dir=work_dir,
            label="gate",
            env=env,
        )
    except Exception as exc:
        return {"method": "sby_transition_cutpoint", "engine": engine, "status": "unverified", "error": str(exc)}

    g_mod = g_data["modules"][top]
    m_mod = m_data["modules"][top]

    g_hints = parse_gate_ff_pin_hints(gold_files) if gold_lib is not None else None
    m_hints = parse_gate_ff_pin_hints(gate_files) if gate_lib is not None else None
    m_pub_names = {
        clean_net_name(wn)
        for wn, wi in m_mod.get("netnames", {}).items()
        if not wi.get("hide_name")
    }
    if m_hints:
        for hmap in m_hints.values():
            m_pub_names.update(hmap.values())
    g_states, g_unsup = extract_state_elements(g_mod, g_hints, other_netnames=m_pub_names)
    m_states, m_unsup = extract_state_elements(m_mod, m_hints)
    if g_unsup or m_unsup:
        return {
            "method": "sby_transition_cutpoint",
            "engine": engine,
            "status": "unverified",
            "error": f"Unsupported state cells: gold={g_unsup[:5]} gate={m_unsup[:5]}",
        }

    # If purely combinational, delegate directly to comb_miter!
    if not g_states and not m_states:
        res = run_comb_miter_sby(
            gold_files=gold_files,
            gate_files=gate_files,
            top=top,
            gold_lib=gold_lib,
            gate_lib=gate_lib,
            extra_models=extra_models,
            work_dir=work_dir / "comb",
            env=env,
            engine=engine,
            ignore_gold_x=ignore_gold_x,
            timeout=timeout,
        )
        res["gold_ffs"] = 0
        res["gate_ffs"] = 0
        res["matched_ffs"] = 0
        return res

    groups, unm_gold, unm_gate = pair_state_elements(g_states, m_states)
    inverted_count = sum(1 for _, mlist in groups if mlist[0][1] == 1)
    twin_count = sum(max(0, len(mlist) - 1) + max(0, len(glist) - 1) for glist, mlist in groups)

    # Soundness rule:
    # - Unmatched GATE FFs cannot be ignored -> return `unverified`.
    # - Unmatched GOLD FFs (when unmatched gate == 0, e.g. dead RISC-V x0 register pruned by
    #   synthesis) are exposed as unconstrained free inputs `sby_dead_{j}` in gold_cut ONLY.
    #   SBY can pass if and only if every primary output and every matched FF is provably
    #   independent of all `sby_dead_{j}`; if a live FF was dropped, SBY immediately fails!
    if unm_gate:
        return {
            "method": "sby_transition_cutpoint",
            "engine": engine,
            "status": "unverified",
            "gold_ffs": len(g_states),
            "gate_ffs": len(m_states),
            "matched_state_vars": len(groups),
            "inverted_ffs": inverted_count,
            "twin_q_qn_ffs": twin_count,
            "unmatched_gold_sample": [u["direct_names"][:2] or [u["cell_name"]] for u in unm_gold[:10]],
            "unmatched_gate_sample": [u["direct_names"][:2] or [u["cell_name"]] for u in unm_gate[:10]],
            "error": f"State bijection incomplete: vars={len(groups)} gold={len(g_states)} gate={len(m_states)} (unm_g={len(unm_gold)}, unm_m={len(unm_gate)})",
            "wall_s": round(time.monotonic() - t0, 3),
        }

    dead_free_gold = [(u, j) for j, u in enumerate(unm_gold)]
    n_dead = len(dead_free_gold)

    # Build cut lists and obligation pairs: every (gold_obs, gate_obs) within each group
    # must match! (For twin Q/Q_N FFs, both Q and Q_N observations are compared against gold.)
    gold_cut_list: list[tuple[dict[str, Any], int, int, int]] = []
    gate_cut_list: list[tuple[dict[str, Any], int, int, int]] = []
    obs_pairs: list[tuple[int, int]] = []
    n_sv = len(groups)
    for sv_idx, (glist, mlist) in enumerate(groups):
        g_obs_ids = []
        for g_st, g_sig in glist:
            oid = len(gold_cut_list)
            gold_cut_list.append((g_st, sv_idx, oid, g_sig))
            g_obs_ids.append(oid)
        m_obs_ids = []
        for m_st, m_sig in mlist:
            oid = len(gate_cut_list)
            gate_cut_list.append((m_st, sv_idx, oid, m_sig))
            m_obs_ids.append(oid)
        for gid in g_obs_ids:
            for mid in m_obs_ids:
                obs_pairs.append((gid, mid))

    gold_cut_v, g_ins, g_outs = _emit_comb_cut_module(g_mod, "gold_cut", n_sv, gold_cut_list, dead_free_gold)
    gate_cut_v, m_ins, m_outs = _emit_comb_cut_module(m_mod, "gate_cut", n_sv, gate_cut_list)
    if g_ins != m_ins or g_outs != m_outs:
        return {
            "method": "sby_transition_cutpoint",
            "engine": engine,
            "status": "failed",
            "error": f"Interface mismatch: gold=({g_ins},{g_outs}) vs gate=({m_ins},{m_outs})",
        }

    (work_dir / "gold_cut.v").write_text(gold_cut_v)
    (work_dir / "gate_cut.v").write_text(gate_cut_v)

    n_g_obs = len(gold_cut_list)
    n_m_obs = len(gate_cut_list)
    n_obs = len(obs_pairs)

    # Build combinational formal miter checking:
    # 1) Every primary output bit
    # 2) Every paired observation's async_clr, async_set, clk_pos (when not in async reset), and next_d (when not in async reset)
    miter_ports = [
        f"input wire [{w-1}:0] {verilog_ident(n)}" if w > 1 else f"input wire {verilog_ident(n)}"
        for n, w in g_ins
    ] + [f"input wire sby_st_{idx}" for idx in range(n_sv)] + [f"input wire sby_dead_{j}" for j in range(n_dead)]

    mlines = ["module miter(\n  " + ",\n  ".join(miter_ports) + "\n);"]
    for n, w in g_outs:
        rng = f"[{w-1}:0] " if w > 1 else ""
        mlines.append(f"  wire {rng}g_out_{n}, m_out_{n};")
    if n_g_obs > 0:
        mlines.append(f"  wire [{n_g_obs-1}:0] g_clk, g_clr, g_set, g_d;")
    if n_m_obs > 0:
        mlines.append(f"  wire [{n_m_obs-1}:0] m_clk, m_clr, m_set, m_d;")

    def inst_conns(prefix: str, out_pfx: str, n_o: int, with_dead: bool) -> str:
        cs = [f".{verilog_ident(n)}({verilog_ident(n)})" for n, _ in g_ins]
        cs += [f".{verilog_ident(n)}({out_pfx}_{n})" for n, _ in g_outs]
        for idx in range(n_sv):
            cs.append(f".sby_st_{idx}(sby_st_{idx})")
        if with_dead:
            for j in range(n_dead):
                cs.append(f".sby_dead_{j}(sby_dead_{j})")
        for oid in range(n_o):
            cs.append(f".sby_clk_{oid}({prefix}_clk[{oid}])")
            cs.append(f".sby_clr_{oid}({prefix}_clr[{oid}])")
            cs.append(f".sby_set_{oid}({prefix}_set[{oid}])")
            cs.append(f".sby_d_{oid}({prefix}_d[{oid}])")
        return ", ".join(cs)

    mlines.append(f"  gold_cut u_gold({inst_conns('g', 'g_out', n_g_obs, True)});")
    mlines.append(f"  gate_cut u_gate({inst_conns('m', 'm_out', n_m_obs, False)});")
    if n_obs > 0:
        g_clk_vec = "{" + ", ".join(f"g_clk[{gid}]" for gid, _ in reversed(obs_pairs)) + "}"
        m_clk_vec = "{" + ", ".join(f"m_clk[{mid}]" for _, mid in reversed(obs_pairs)) + "}"
        g_clr_vec = "{" + ", ".join(f"g_clr[{gid}]" for gid, _ in reversed(obs_pairs)) + "}"
        m_clr_vec = "{" + ", ".join(f"m_clr[{mid}]" for _, mid in reversed(obs_pairs)) + "}"
        g_set_vec = "{" + ", ".join(f"g_set[{gid}]" for gid, _ in reversed(obs_pairs)) + "}"
        m_set_vec = "{" + ", ".join(f"m_set[{mid}]" for _, mid in reversed(obs_pairs)) + "}"
        g_d_vec = "{" + ", ".join(f"g_d[{gid}]" for gid, _ in reversed(obs_pairs)) + "}"
        m_d_vec = "{" + ", ".join(f"m_d[{mid}]" for _, mid in reversed(obs_pairs)) + "}"
        mlines.append(f"  wire [{n_obs-1}:0] og_clk = {g_clk_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] om_clk = {m_clk_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] og_clr = {g_clr_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] om_clr = {m_clr_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] og_set = {g_set_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] om_set = {m_set_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] og_d   = {g_d_vec};")
        mlines.append(f"  wire [{n_obs-1}:0] om_d   = {m_d_vec};")
    mlines.append("  always @(*) begin")
    for n, w in g_outs:
        mlines.append(f"    assert(g_out_{n} == m_out_{n});")
    if n_obs > 0:
        mlines.append("    assert(og_clr == om_clr);")
        mlines.append("    assert(og_set == om_set);")
        mlines.append("    assert(((og_clr | og_set) | ~(og_clk ^ om_clk)) == {" + str(n_obs) + "{1'b1}});")
        mlines.append("    assert(((og_clr | og_set) | ~(og_d ^ om_d)) == {" + str(n_obs) + "{1'b1}});")
    mlines.append("  end")
    mlines.append("endmodule\n")
    (work_dir / "miter.sv").write_text("\n".join(mlines))

    has_gold_x = "1'bx" in gold_cut_v
    if has_gold_x and ignore_gold_x:
        wrap_lines = []
        for mod_tag, cut_mod, n_o, is_gold_side in (("wrap_gold", "gold_cut", n_g_obs, True), ("wrap_gate", "gate_cut", n_m_obs, False)):
            w_ports = [
                f"input wire [{w-1}:0] {verilog_ident(n)}" if w > 1 else f"input wire {verilog_ident(n)}"
                for n, w in g_ins
            ] + [f"input wire sby_st_{idx}" for idx in range(n_sv)] + [f"input wire sby_dead_{j}" for j in range(n_dead)]
            w_ports += [
                f"output wire [{w-1}:0] out_{n}" if w > 1 else f"output wire out_{n}"
                for n, w in g_outs
            ]
            if n_obs > 0:
                w_ports += [
                    f"output wire [{n_obs-1}:0] st_clr",
                    f"output wire [{n_obs-1}:0] st_set",
                    f"output wire [{n_obs-1}:0] st_clk",
                    f"output wire [{n_obs-1}:0] st_d",
                ]
            wrap_lines.append(f"module {mod_tag}(\n  " + ",\n  ".join(w_ports) + "\n);")
            if n_o > 0:
                wrap_lines.append(f"  wire [{n_o-1}:0] raw_clk, raw_clr, raw_set, raw_d;")
            cs = [f".{verilog_ident(n)}({verilog_ident(n)})" for n, _ in g_ins]
            cs += [f".{verilog_ident(n)}(out_{n})" for n, _ in g_outs]
            for idx in range(n_sv):
                cs.append(f".sby_st_{idx}(sby_st_{idx})")
            if is_gold_side:
                for j in range(n_dead):
                    cs.append(f".sby_dead_{j}(sby_dead_{j})")
            for oid in range(n_o):
                cs.append(f".sby_clk_{oid}(raw_clk[{oid}])")
                cs.append(f".sby_clr_{oid}(raw_clr[{oid}])")
                cs.append(f".sby_set_{oid}(raw_set[{oid}])")
                cs.append(f".sby_d_{oid}(raw_d[{oid}])")
            wrap_lines.append(f"  {cut_mod} u_cut(" + ", ".join(cs) + ");")
            if n_obs > 0:
                idxs = [gid if is_gold_side else mid for gid, mid in reversed(obs_pairs)]
                wrap_lines.append("  assign st_clr = {" + ", ".join(f"raw_clr[{i}]" for i in idxs) + "};")
                wrap_lines.append("  assign st_set = {" + ", ".join(f"raw_set[{i}]" for i in idxs) + "};")
                clk_v = "{" + ", ".join(f"raw_clk[{i}]" for i in idxs) + "}"
                d_v = "{" + ", ".join(f"raw_d[{i}]" for i in idxs) + "}"
                wrap_lines.append(f"  assign st_clk = (~(st_clr | st_set)) & ({clk_v});")
                wrap_lines.append(f"  assign st_d   = (~(st_clr | st_set)) & ({d_v});")
            wrap_lines.append("endmodule\n")
        (work_dir / "wrappers.v").write_text("\n".join(wrap_lines))
        sby_text = f"""[options]
mode prove
depth 1

[engines]
{engine}

[script]
read_verilog gold_cut.v
read_verilog gate_cut.v
read_verilog wrappers.v
hierarchy -check -top wrap_gold
flatten; opt_expr -keepdc; opt_clean
design -stash wgold
design -reset

read_verilog gold_cut.v
read_verilog gate_cut.v
read_verilog wrappers.v
hierarchy -check -top wrap_gate
flatten; opt_expr -keepdc; opt_clean
design -stash wgate
design -reset

design -copy-from wgold -as wgold wrap_gold
design -copy-from wgate -as wgate wrap_gate
miter -equiv -flatten -ignore_gold_x -make_assert wgold wgate miter
prep -top miter
xprop -assume-def-inputs -formal
opt_clean

[files]
gold_cut.v
gate_cut.v
wrappers.v
"""
    else:
        sby_text = f"""[options]
mode prove
depth 1

[engines]
{engine}

[script]
read_verilog gold_cut.v
read_verilog gate_cut.v
read_verilog -formal miter.sv
prep -top miter

[files]
gold_cut.v
gate_cut.v
miter.sv
"""

    (work_dir / "check.sby").write_text(sby_text)
    stdout = stderr = ""
    try:
        rc, stdout, stderr, sby_dt = run_cmd(["sby", "-f", "check.sby"], cwd=work_dir, env=env, timeout=timeout)
        status, done = parse_sby_result(rc, stdout, stderr)
    except subprocess.TimeoutExpired:
        status, done, sby_dt = "unverified", f"TIMEOUT({timeout}s)", float(timeout)

    res: dict[str, Any] = {
        "method": "sby_transition_cutpoint",
        "engine": engine,
        "status": status,
        "sby_done": done,
        "gold_ffs": len(g_states),
        "gate_ffs": len(m_states),
        "matched_state_vars": len(groups),
        "inverted_ffs": inverted_count,
        "twin_q_qn_ffs": twin_count,
        "unmatched_gold_free_inputs": n_dead,
        "gold_has_x": has_gold_x,
        "sby_wall_s": sby_dt,
        "wall_s": round(time.monotonic() - t0, 3),
    }
    if status != "passed":
        # Capture concise diagnostic line from SBY output
        diag = []
        for line in (stdout + "\n" + stderr).splitlines():
            if any(k in line for k in ("ERROR:", "Assert failed", "returned FAIL", "counterexample")):
                diag.append(line.strip())
                if len(diag) >= 6:
                    break
        if diag:
            res["diagnostics"] = diag
    return res


def verify_pair(
    *,
    mode: str,
    top: str,
    gold_files: list[Path],
    gate_files: list[Path],
    gold_is_gate: bool,
    gate_is_gate: bool,
    lib_path: Path,
    work_dir: Path,
    extra_models: list[Path] | None = None,
    include_dirs: list[Path] | None = None,
    defines: list[str] | None = None,
    lef_paths: list[Path] | None = None,
    gate_is_powered: bool = False,
    supply_ports: tuple[str, str] = ("VDD", "VSS"),
    clock_port: str | None = None,
    reset_port: str | None = None,
    reset_active_low: bool = False,
    ignore_gold_x: bool = True,
    engine: str = "abc &get; &fraig; &put; pdr",
    pdr_engine: str = "abc pdr",
    timeout: int = 180,
) -> dict[str, Any]:
    """High-level wrapper handling RTL sv2v preparation and LEF-checked powered-netlist stripping."""
    work_dir = work_dir.resolve()
    work_dir.mkdir(parents=True, exist_ok=True)
    gold_files = [p.resolve() for p in gold_files]
    gate_files = [p.resolve() for p in gate_files]
    extra_models = [p.resolve() for p in (extra_models or [])]
    lef_paths = [p.resolve() for p in (lef_paths or [])] or None
    lib_path = lib_path.resolve()
    env = make_env()

    if not gold_is_gate:
        gold_v, frontend = prepare_gold_rtl(
            gold_files, top, work_dir, env, include_dirs=include_dirs, defines=defines
        )
        gold_in = [gold_v]
        gold_lib = None
    else:
        gold_in = list(gold_files)
        gold_lib = lib_path
        frontend = "liberty+verilog"

    powered_info = None
    if gate_is_powered:
        if not lef_paths:
            raise ValueError("lef_paths is required when gate_is_powered=True")
        if len(gate_files) != 1:
            raise ValueError("gate_is_powered expects a single powered netlist file")
        lef_pins = parse_lef_pins(lef_paths)
        unpowered_v = work_dir / "gate_unpowered.v"
        try:
            powered_info = strip_powered_netlist(
                gate_files[0], unpowered_v, lef_pins, supply_ports
            )
        except Exception as exc:
            return {
                "method": f"sby_{mode}",
                "status": "failed",
                "error": str(exc),
            }
        gate_in = [unpowered_v]
    else:
        gate_in = list(gate_files)
    gate_lib = lib_path if gate_is_gate else None

    if mode == "comb":
        res = run_comb_miter_sby(
            gold_files=gold_in,
            gate_files=gate_in,
            top=top,
            gold_lib=gold_lib,
            gate_lib=gate_lib,
            extra_models=extra_models,
            work_dir=work_dir,
            env=env,
            engine=engine,
            ignore_gold_x=ignore_gold_x,
            timeout=timeout,
        )
    elif mode == "monolithic":
        reset_active = (0 if reset_active_low else 1) if reset_port else None
        res = run_monolithic_pdr_sby(
            gold_files=gold_in,
            gate_files=gate_in,
            top=top,
            gold_lib=gold_lib,
            gate_lib=gate_lib,
            extra_models=extra_models,
            reset_port=reset_port,
            reset_active=reset_active,
            clock_port=clock_port,
            work_dir=work_dir,
            env=env,
            engine=pdr_engine,
            timeout=timeout,
        )
    else:
        res = run_transition_cutpoint_sby(
            gold_files=gold_in,
            gate_files=gate_in,
            top=top,
            gold_lib=gold_lib,
            gate_lib=gate_lib,
            extra_models=extra_models,
            work_dir=work_dir,
            env=env,
            engine=engine,
            ignore_gold_x=ignore_gold_x,
            timeout=timeout,
        )
    res["gold_frontend"] = frontend
    if powered_info is not None:
        res["powered_strip"] = powered_info
    return res


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--gold", nargs="+", required=True, type=Path, help="Gold RTL or netlist file(s)")
    ap.add_argument("--gate", action="extend", nargs="+", required=True, type=Path, help="Gate netlist file(s)")
    ap.add_argument("--top", required=True, help="Top module name")
    ap.add_argument("--gold-lib", type=Path, default=None, help="Liberty file if --gold is a gate netlist")
    ap.add_argument("--gate-lib", type=Path, required=True, help="Liberty file for --gate netlist")
    ap.add_argument("--lef", action="append", type=Path, default=[], help="LEF file(s) required when --gate-powered is set")
    ap.add_argument("--gate-powered", action="store_true", help="Strip LEF-verified PG pins and physical-only cells from --gate")
    ap.add_argument("--extra-model", action="append", type=Path, default=[], help="Extra Verilog cell/macro behavioral model(s)")
    ap.add_argument("--mode", choices=["auto", "comb", "monolithic", "transition", "both"], default="auto")
    ap.add_argument("--engine", default="abc &get; &fraig; &put; pdr", help="SBY engine for transition/comb (default: abc &get; &fraig; &put; pdr)")
    ap.add_argument("--pdr-engine", default="abc pdr", help="SBY engine for monolithic temporal proof (default: abc pdr)")
    ap.add_argument("--reset-port", default=None, help="Reset port name for monolithic proof")
    ap.add_argument("--reset-active", type=int, choices=[0, 1], default=None, help="Active level of reset port (0 or 1)")
    ap.add_argument("--clock-port", default=None, help="Clock port name for monolithic proof")
    ap.add_argument("--no-ignore-gold-x", action="store_true", help="Require exact X equality instead of gold-X refinement")
    ap.add_argument("--timeout", type=int, default=180)
    ap.add_argument("--work-dir", type=Path, default=None)
    args = ap.parse_args()
    if args.gate_powered and len(args.gate) != 1:
        ap.error("--gate-powered expects a single powered netlist file")

    env = make_env()
    tmp_ctx = None
    if args.work_dir is None:
        tmp_ctx = tempfile.TemporaryDirectory(prefix="rusteda_sby_")
        wdir = Path(tmp_ctx.name)
    else:
        wdir = args.work_dir.resolve()
        wdir.mkdir(parents=True, exist_ok=True)

    try:
        gold_files = [p.resolve() for p in args.gold]
        gate_files = [p.resolve() for p in args.gate]
        if args.gold_lib is None:
            gold_v, frontend = prepare_gold_rtl(gold_files, args.top, wdir, env)
            gold_in = [gold_v]
        else:
            gold_in = gold_files
            frontend = "liberty+verilog"

        if args.gate_powered:
            if not args.lef:
                raise SystemExit("--lef is required when --gate-powered is set")
            lef_pins = parse_lef_pins([p.resolve() for p in args.lef])
            unpowered_v = wdir / "gate_unpowered.v"
            powered_info = strip_powered_netlist(gate_files[0], unpowered_v, lef_pins, ("VDD", "VSS"))
            gate_in = [unpowered_v]
        else:
            powered_info = None
            gate_in = gate_files

        ignore_x = not args.no_ignore_gold_x
        out: dict[str, Any] = {
            "schema": "rusteda.yosys-sby-check.v1",
            "top": args.top,
            "gold_frontend": frontend,
            "checks": {},
        }
        if powered_info is not None:
            out["powered_strip"] = powered_info

        if args.mode in ("comb",):
            out["checks"]["comb"] = run_comb_miter_sby(
                gold_files=gold_in, gate_files=gate_in, top=args.top,
                gold_lib=args.gold_lib, gate_lib=args.gate_lib,
                extra_models=args.extra_model, work_dir=wdir / "comb",
                env=env, engine=args.engine, ignore_gold_x=ignore_x, timeout=args.timeout,
            )
        elif args.mode in ("monolithic",):
            out["checks"]["monolithic"] = run_monolithic_pdr_sby(
                gold_files=gold_in, gate_files=gate_in, top=args.top,
                gold_lib=args.gold_lib, gate_lib=args.gate_lib,
                extra_models=args.extra_model, reset_port=args.reset_port,
                reset_active=args.reset_active, clock_port=args.clock_port,
                work_dir=wdir / "monolithic", env=env, engine=args.pdr_engine, timeout=args.timeout,
            )
        else:
            tr = run_transition_cutpoint_sby(
                gold_files=gold_in, gate_files=gate_in, top=args.top,
                gold_lib=args.gold_lib, gate_lib=args.gate_lib,
                extra_models=args.extra_model, work_dir=wdir / "transition",
                env=env, engine=args.engine, ignore_gold_x=ignore_x, timeout=args.timeout,
            )
            out["checks"]["transition"] = tr
            if args.mode == "both" and tr.get("gold_ffs", 0) > 0:
                out["checks"]["monolithic"] = run_monolithic_pdr_sby(
                    gold_files=gold_in, gate_files=gate_in, top=args.top,
                    gold_lib=args.gold_lib, gate_lib=args.gate_lib,
                    extra_models=args.extra_model, reset_port=args.reset_port,
                    reset_active=args.reset_active, clock_port=args.clock_port,
                    work_dir=wdir / "monolithic", env=env, engine=args.pdr_engine, timeout=args.timeout,
                )

        statuses = [c["status"] for c in out["checks"].values()]
        out["status"] = "failed" if "failed" in statuses else ("unverified" if "unverified" in statuses else "passed")
        print(json.dumps(out, indent=2))
        return {"passed": 0, "failed": 1, "unverified": 3}[out["status"]]
    finally:
        if tmp_ctx is not None:
            tmp_ctx.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
