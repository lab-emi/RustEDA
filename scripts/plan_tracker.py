#!/usr/bin/env python3
"""Lock RTL-to-GDS benchmark evidence and record development-plan gate status."""

from __future__ import annotations

import argparse
from contextlib import contextmanager, suppress
import hashlib
from itertools import islice
import json
import os
from pathlib import Path
import re
import resource
import selectors
import shutil
import signal
import stat
from statistics import median
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
RECEIPT_DIR = Path(".work/plan-receipts")
ENV_SCHEMA = "rusteda.plan-env-snapshot.v1"
PHASE_SCHEMA = "rusteda.plan-phase-receipt.v1"
PHASES = range(11)
MIB = 1024 * 1024
MAX_JSON_BYTES = 2 * MIB
MAX_CAPTURE_BYTES = 64 * 1024
TAIL_BYTES = 4096
MAX_HASH_BYTES = 512 * MIB
PROBE_TIMEOUT = 5

# Pin the original receipts independently of their smaller, path-free projections.
HISTORICAL_COMMIT = "7ab61b556e0d1edbdcc53c7c652e2d76e6c6544b"
PROJECTION_DIR = Path("benchmarks/history/librelane")
PROJECTION_SCHEMA = "rusteda.historical-baseline.v1"
PROJECTION_SHA256 = {
    "ihp": "47b6b1436b5e40c2c921233cd9b1c55d7fb03b04bc5737d3cb418ec1c47f73b1",
    "sky130": "bd1c54e02e29b8f0b9b0b325caede4b95c7d5fb90580c0612f84c73b67dd22c5",
    "tight_clock": "039c4194d788658ca477bdfdf3ddb7baf21cdd1f4e22311d12686ca939ba1d93",
    "multi_design": "545bd7920d2e33dc8830c1160811b0a5349921a1c97abbdffd0cbf774306c6e9",
    "paired_qor": "0529a07242aa7a67426615532795fb1b5da1e39f3b47db4c7b88cc147197c3fb",
    "gf180_pair": "03624b0c68e86f2df603f40aaa1835ad9c5261b8999d0d62d46c26ccfa77d853",
    "gf180_layout": "c581a171d4a989b52cd4c408a555cc7e11b24f7cfb9cfca7b98651802036a5bf",
    "gf180_fill": "3540e0763696b07aa153517ea609a77927cf25bd1fab1c9fc135d3ecb53d49c4",
}

BASELINE_RECEIPTS = {
    "ihp": ("ibex-sg13g2-ez130-host-20261113.json",
            "3e5d56cb2a6ab1ffae82a120ea5983bdf04e7844cd10ed3e2eed38a8d0127b84",
            "rusteda.ibex-host-benchmark.v1"),
    "sky130": ("evidence/ibex-three-pdk/sky130-clean-single-binary.json",
               "2062212709cbadd955b21629f1044611f382d473ab779d90d2c0465ced25606a",
               "rusteda.paired-bench-report.v1"),
    "tight_clock": ("evidence/tight-clock-fmax/results.json",
                    "9374a9e0aed619040180b8556084e81237b0b7a3f47712c6d20113986f3297e1",
                    "rusteda.tight-clock-fmax-evidence.v1"),
    "multi_design": ("evidence/multi-design/results.json",
                     "74cdbb411df1207ce7a6a269ba8af73578cfccae4b3bf80b7d95e336074d87ac",
                     "rusteda.multi-design-evidence.v1"),
    "paired_qor": ("evidence/ibex-three-pdk/paired-qor.json",
                   "439fdfddb042a88d9f2bf2a487085eb052fe67de1f2785fd6d6bcbddd18f4d79",
                   "rusteda.ibex-three-pdk-paired-qor.v1"),
}
SUPPLEMENTAL_RECEIPTS = {
    "gf180_pair": ("evidence/ibex-three-pdk/gf180-gds-producer-pair.json",
                   "9c089d2763f134dd05aec62615d9169551f5b05e538a9e0aa62f93cfdab67ee4",
                   "rusteda.ibex-gds-producer-pair.v1"),
    "gf180_layout": ("evidence/ibex-three-pdk/gf180-native-layout.json",
                     "55d98b6278b78d0da823f126569bfc1d8df2efa9b4ae305a728dbbe798b5df2f",
                     "rusteda.ibex-native-layout-evidence.v1"),
    "gf180_fill": ("evidence/ibex-three-pdk/gf180-port-reproduction.json",
                   "6214771c52197ae741ea4373d19401191181ee8834ba3e5f3ff113d5b645fb50",
                   "rusteda.port-reproduction.v1"),
}

TOOL_PROBES = {
    "rustc": (("--version", "--verbose"),),
    "cargo": (("--version", "--verbose"),),
    "klayout": (("-v",),),
    "magic": (("--version",), ("-dnull", "-noconsole", "-rcfile", os.devnull)),
    "netgen": (("--version",), ("-batch",)),
    "openroad": (("-version",),),
    "opensta": (("-version",),),
    "yosys": (("-V",),),
    "abc": (("-q", "version"),),
    "verilator": (("--version",),),
    "iverilog": (("-V",),),
    "vvp": (("-V",),),
    "ngspice": (("--version",),),
    "sv2v": (("--version",),),
    "openvaf-r": (("--version",),),
}
TOOL_ALIASES = {"opensta": ("opensta", "sta"), "abc": ("abc", "yosys-abc", "berkeley-abc")}
PDKS = {
    "ihp-sg13g2": ("RUSTEDA_IHP_ROOT", "sg13g2_stdcell", (
        "ihp-open-pdk/ihp-sg13g2", "ihp-open-pdk/*/root/ihp-sg13g2",
    )),
    "sky130A": ("RUSTEDA_SKY130_ROOT", "sky130_fd_sc_hd", (
        "sky130/sky130A", "sky130/versions/*/sky130A",
        "sky130/*/root/ciel/sky130/versions/*/sky130A",
    )),
    "gf180mcuD": ("RUSTEDA_GF180_ROOT", "gf180mcu_fd_sc_mcu7t5v0", (
        "gf180mcu/gf180mcuD", "gf180mcu/*/root/share/pdk/gf180mcuD",
    )),
}


@contextmanager
def regular_file(path: Path, limit: int):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode):
            raise ValueError(f"{path}: expected a regular file")
        if info.st_size > limit:
            raise ValueError(f"{path}: exceeds {limit} bytes")
        yield stream


def read_bytes(path: Path) -> bytes:
    with regular_file(path, MAX_JSON_BYTES) as stream:
        data = stream.read(MAX_JSON_BYTES + 1)
    if len(data) > MAX_JSON_BYTES:
        raise ValueError(f"{path}: exceeds {MAX_JSON_BYTES} bytes")
    return data


def json_object(data: bytes | str) -> dict:
    def reject_constant(value: str):
        raise ValueError(f"invalid JSON number {value}")

    value = json.loads(data, parse_constant=reject_constant)
    if not isinstance(value, dict):
        raise ValueError("expected a JSON object")
    return value


def fingerprint(path: Path, limit: int = MAX_HASH_BYTES) -> dict:
    digest = hashlib.sha256()
    length = 0
    with regular_file(path, limit) as stream:
        while chunk := stream.read(min(MIB, limit + 1 - length)):
            length += len(chunk)
            if length > limit:
                raise ValueError(f"{path}: exceeds {limit} bytes")
            digest.update(chunk)
    return {"sha256": digest.hexdigest(), "bytes": length}


def write_receipt(path: Path, receipt: dict) -> None:
    data = json.dumps(receipt, sort_keys=True, indent=2, allow_nan=False) + "\n"
    path.parent.mkdir(parents=True, exist_ok=True)
    stream = tempfile.NamedTemporaryFile(dir=path.parent, encoding="utf-8", mode="w", delete=False)
    temporary = Path(stream.name)
    try:
        with stream:
            stream.write(data)
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def load_baselines(root: Path) -> dict:
    receipts, sources = {}, {}
    for name, (relative, pinned, schema) in (BASELINE_RECEIPTS | SUPPLEMENTAL_RECEIPTS).items():
        path = PROJECTION_DIR / f"{name}.json"
        try:
            data = read_bytes(root / path)
        except FileNotFoundError:
            if name in BASELINE_RECEIPTS:
                raise
            sources[name] = {"path": path.as_posix(), "status": "unverified", "reason": "missing receipt"}
            continue
        actual = hashlib.sha256(data).hexdigest()
        if actual != PROJECTION_SHA256[name]:
            raise ValueError(f"{path}: SHA-256 mismatch for historical projection")
        receipt = json_object(data)
        source = receipt["original"]
        if (receipt.get("schema") != PROJECTION_SCHEMA or source["schema"] != schema
                or source["path"] != f"docs/benchmarks/{relative}" or source["sha256"] != pinned
                or source["commit"] != HISTORICAL_COMMIT):
            raise ValueError(f"{path}: historical source identity mismatch")
        receipts[name] = receipt["measurements"]
        sources[name] = {"path": path.as_posix(), "sha256": actual, "bytes": len(data),
                         "schema": PROJECTION_SCHEMA, "status": "verified", "original": source,
                         "live_comparison": "unverified"}

    gf180 = {"flows": {}}
    for name in SUPPLEMENTAL_RECEIPTS:
        gf180.update(receipts.get(name, {}))
    return {
        "sources": sources,
        "ibex": {"ihp-sg13g2": receipts["ihp"], "sky130A": receipts["sky130"], "gf180mcuD": gf180},
        "paired_qor": receipts["paired_qor"],
        "tight_clock": receipts["tight_clock"],
        "multi_design": receipts["multi_design"],
    }


def ihp_baseline(receipt: dict) -> dict:
    flows = {}
    for name, flow in receipt["implementations"].items():
        producer = flow["producer"] if name == "RustEDA" else flow["flow"]
        flows[name.lower()] = {
            "wall_seconds": producer["wall_seconds"],
            "peak_rss_kib": producer["peak_rss_kib"],
            "cgroup_peak_bytes": producer["cgroup_v1_memory_peak_bytes"],
            "producer_stage_seconds": producer["stage_seconds"],
            "end_to_end_seconds": flow["end_to_end_seconds"],
            "end_to_end_scope": flow["end_to_end_scope"],
            "shared_gate_peak_rss_kib": flow["shared_gate_peak_rss_kib"],
            "external_tool_seconds": {"sv2v_preparation": receipt["preparation"]["seconds"],
                                      **flow["shared_gate_seconds"]},
            "qor": flow["qor"],
            "verdicts": receipt["gate_pass"][name],
        }
    native = receipt["implementations"]["RustEDA"]
    reference = receipt["implementations"]["LibreLane"]
    extraction = receipt["modules"]["extraction"]
    extraction_t2 = {
        "rusteda": extraction["contenders"]["rustroad_extract_t2"],
        "openrcx": extraction["contenders"]["openrcx_t2"],
    }
    return {
        "design": receipt["design"]["top"],
        "status": receipt["status"],
        "producer_scope": "IHP host campaign producer with flow-specific signoff steps",
        "flows": flows,
        "external_tool_scope": "Separate shared gate measurements with mixed native and external steps",
        "foundry_check_schedule": native["foundry_check_schedule"],
        "matched_schedule_end_to_end_seconds": {
            "rusteda": native["end_to_end_seconds"],
            "librelane": reference["end_to_end_seconds_native_check_schedule"],
        },
        "comparison_eligibility": receipt["ratios"],
        "two_thread_def_extraction": {
            "flows": {name: {metric: flow[metric] for metric in ("median_wall_seconds", "worst_peak_rss_kib")}
                      for name, flow in extraction_t2.items()},
            "total_cap_pf": {name: facts["total_cap_pf"] for name, facts in extraction["spef"].items()},
        },
    }


def sky130_baseline(receipt: dict) -> dict:
    confirm = receipt["phases"]["confirm"]
    flows = {}
    for name, arm in (("rusteda", confirm["candidate"]), ("librelane", confirm["reference"])):
        samples = [sample for sample in confirm["samples"] if sample["arm"] == arm]
        endpoints = confirm["arms"][arm]["endpoints"]
        signoff = receipt["paired_signoff_and_qor"][arm]
        flows[name] = {
            "wall_seconds": endpoints["gds"]["median"],
            "end_to_end_seconds": endpoints["full_signoff"].get("median"),
            "peak_rss_kib": signoff.get("process_peak_rss_kib"),
            "median_cgroup_peak_bytes": median(sample["producer_peak_bytes"] for sample in samples),
            "ss_fmax_mhz": signoff["setup_fmax_ss_mhz"],
            "qor": {"standard_cell_area_um2": signoff["stdcell_area_um2"],
                    **{key: signoff[key] for key in ("timing", "density_util_pct", "drc",
                                                     "antenna_violations", "modeled_power_10mhz_tt_mw")}},
            "verdicts": next(sample["verdicts"] for sample in samples if sample["id"] == signoff["sample_id"]),
            "external_tool_seconds": None,
        }
    return {
        "producer_scope": "Median through GDS in three confirm blocks",
        "flows": flows,
        "producer_speedup": confirm["comparisons"]["gds"]["ratio_of_medians"],
        "external_tool_scope": "Per-tool timings are absent from the clean single-binary receipt",
    }


def gf180_baseline(receipts: dict) -> dict:
    baseline = {}
    if pair := receipts.get("gf180_pair"):
        baseline = {"producer_scope": "One sequential paired sample per flow through GDS", "flows": {}}
        for name, flow in pair["flows"].items():
            baseline["flows"][name.lower()] = {
                "wall_seconds": flow["wall_seconds"],
                "cgroup_peak_bytes": flow["peak_memory_bytes"],
                "peak_rss_kib": None,
                "end_to_end_seconds": None,
                "verdicts": pair["shared_checks"][name],
                "external_tool_seconds": None,
            }
    if layout := receipts.get("gf180_layout"):
        baseline["native_layout"] = {
            "producer_wall_seconds": layout["producer"]["observed_wall_seconds"],
            "cgroup_peak_bytes": layout["producer"]["cgroup_peak_bytes"],
            "qor": {key: layout[key] for key in ("standard_cell_area_um2", "timing_corners", "drc")},
        }
    if fill := receipts.get("gf180_fill"):
        baseline["floating_fill_seconds"] = next(stage["seconds"] for stage in fill["stages"]
                                                 if stage["stage"] == "floating-fill")
    return baseline


def tight_clock_baseline(receipt: dict) -> dict:
    runs = {}
    for name, run in receipt["runs"].items():
        producer = run["producer"]
        rss = producer.get("peak_rss_kib")
        if rss is None and "peak_rss_mib" in producer:
            rss = round(producer["peak_rss_mib"] * 1024)
        ppa = run["ppa"]
        runs[name] = {
            "pdk": run["pdk"],
            "target_period_ns": run["target_period_ns"],
            "wall_seconds": producer["wall_seconds"],
            "peak_rss_kib": rss,
            "ss_fmax_mhz": ppa["ss_fmax_tight_sdc"]["fmax_mhz"],
            "qor": {"standard_cell_area_um2": run["stdcell_area_um2"], "timing": ppa["target_timing"]},
            "gates": run["gates"],
        }
    return {"scope": receipt["scope"], "runs": runs, "original_clocks": receipt["baselines_100ns_area0"]}


def multi_design_baseline(receipt: dict) -> dict:
    targets = {}
    for name, target in receipt["targets"].items():
        flows = {}
        for arm in ("rusteda", "librelane"):
            flow = target[arm]
            flows[arm] = {
                "wall_seconds": flow["producer_wall_seconds"],
                "peak_rss_kib": flow["producer_peak_rss_kib"],
                "signoff_wall_seconds": flow["signoff_wall_seconds"],
                "external_tool_seconds": None,
                "ss_fmax_mhz": flow["timing"]["ss_fmax_mhz"],
                "qor": {"standard_cell_area_um2": flow["std_cell_area_um2"],
                        **{key: flow[key] for key in ("utilization_pct", "routed_wirelength_um", "via_count", "timing")}},
                "verdicts": flow["verdicts"],
            }
        native, reference = flows["rusteda"], flows["librelane"]
        targets[name] = {
            "design": target["top"],
            "pdk": target["pdk"],
            "clock_period_ns": target["clock_period_ns"],
            "flows": flows,
            "producer_speedup": round(reference["wall_seconds"] / native["wall_seconds"], 6),
            "producer_rss_ratio": round(reference["peak_rss_kib"] / native["peak_rss_kib"], 6),
        }
    return {"scope": receipt["scope"], "targets": targets}


def address_space_limit(memory_mib: int) -> None:
    soft, hard = resource.getrlimit(resource.RLIMIT_AS)
    ceiling = min(value for value in (memory_mib * MIB, soft, hard) if value != resource.RLIM_INFINITY)
    resource.setrlimit(resource.RLIMIT_AS, (ceiling, ceiling))


def process_group_rss_kib(pgid: int, timeout: float) -> int:
    # macOS rejects RLIMIT_AS. ps reports resident KiB for the selected group.
    sample = subprocess.run(["/bin/ps", "-g", str(pgid), "-o", "rss="], timeout=timeout,
                            capture_output=True, check=False)
    if sample.returncode and not (sample.returncode == 1 and not sample.stderr):
        raise ValueError("could not sample process-group RSS")
    return sum(int(line) for line in sample.stdout.split())


def run_process(command: tuple[str, ...], cwd: Path, timeout: float,
                memory_mib: int | None = None) -> dict:
    """Keep only the tail of each stream and kill the subprocess group on expiry."""
    started = time.monotonic()
    deadline = started + timeout
    sampled = memory_mib is not None and sys.platform == "darwin"
    preexec = None
    if memory_mib is not None and not sampled:
        preexec = lambda: address_space_limit(memory_mib)
    output = {"stdout": bytearray(), "stderr": bytearray()}
    truncated = set()
    reason = None
    exit_code = None
    peak_group_rss_kib = None
    try:
        process = subprocess.Popen(
            command, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, start_new_session=True, preexec_fn=preexec,
            env={**os.environ, "LC_ALL": "C", "RUSTUP_AUTO_INSTALL": "0"},
        )
        try:
            next_sample = started
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ, "stdout")
                selector.register(process.stderr, selectors.EVENT_READ, "stderr")
                while selector.get_map() or process.poll() is None:
                    now = time.monotonic()
                    remaining = deadline - now
                    if remaining <= 0:
                        reason = "timeout"
                        break
                    if sampled and now >= next_sample:
                        rss = process_group_rss_kib(process.pid, min(remaining, 1))
                        peak_group_rss_kib = max(peak_group_rss_kib or 0, rss)
                        next_sample = now + 0.1
                        if rss > memory_mib * 1024:
                            reason = "memory limit exceeded"
                            break
                    for key, _ in selector.select(min(remaining, 0.1)):
                        chunk = os.read(key.fd, 16 * 1024)
                        if not chunk:
                            selector.unregister(key.fileobj)
                            continue
                        buffer = output[key.data]
                        buffer.extend(chunk)
                        if len(buffer) > MAX_CAPTURE_BYTES:
                            truncated.add(key.data)
                            del buffer[:-MAX_CAPTURE_BYTES]
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            reason = str(error)
        finally:
            if reason or process.poll() is None:
                with suppress(ProcessLookupError):
                    os.killpg(process.pid, signal.SIGKILL)
            process.stdout.close()
            process.stderr.close()
            exit_code = process.wait(timeout=2)
    except (OSError, subprocess.SubprocessError) as error:
        reason = reason or str(error)
    return {
        "exit_code": exit_code, "wall_seconds": round(time.monotonic() - started, 6),
        "stdout": output["stdout"].decode(errors="replace"),
        "stderr": output["stderr"].decode(errors="replace"),
        "stdout_truncated": "stdout" in truncated, "reason": reason,
        "sampled_peak_group_rss_kib": peak_group_rss_kib,
    }


def find_tool(name: str) -> Path | None:
    if name in ("cargo", "rustc"):
        proxy = Path.home() / ".cargo/bin" / name
        if proxy.is_file() and os.access(proxy, os.X_OK):
            return proxy.absolute()
    for alias in TOOL_ALIASES.get(name, (name,)):
        if found := shutil.which(alias):
            return Path(found).absolute()
    return None


def tool_snapshot(name: str, root: Path, scratch: Path) -> dict:
    launcher = find_tool(name)
    if not launcher:
        return {"status": "missing", "path": None, "sha256": None, "version": None}

    result = {"status": "available", "path": str(launcher), "sha256": None, "version": None}
    rust_tool = name in ("cargo", "rustc")
    try:
        path = launcher.resolve(strict=True)
        command = launcher
        if rust_tool and path.name == "rustup":
            selected = run_process((str(path), "which", name), root, PROBE_TIMEOUT)
            if selected["exit_code"] != 0 or selected["reason"]:
                raise ValueError("rustup could not resolve the repository toolchain")
            result["launcher"] = str(launcher)
            command = path = Path(selected["stdout"].strip()).resolve(strict=True)
        result.update(path=str(path), **fingerprint(path))
    except (OSError, ValueError, RuntimeError) as error:
        result["error"] = str(error)
        return result

    for args in TOOL_PROBES[name]:
        probe = run_process((str(command), *args), root if rust_tool else scratch, PROBE_TIMEOUT)
        if probe["exit_code"] != 0 or probe["reason"]:
            continue
        lines = (probe["stdout"] + "\n" + probe["stderr"]).splitlines()
        version = next((line.strip() for line in lines if line.strip()
                        and not line.startswith(("*", "Usage:", "usage:"))), None)
        if name in ("magic", "netgen"):
            version = next((line.strip() for line in lines
                            if re.match(rf"^\s*(?:{name}\s+)?\d+\.\d+", line, re.I)), None)
        if name == "ngspice":
            version = next((line.strip("* ") for line in lines if "ngspice-" in line), version)
        if version:
            result["version"] = version
            return result
    result["error"] = "version probe did not report a version"
    return result


def pdk_roots(name: str, base: Path) -> list[Path]:
    variable, library, patterns = PDKS[name]
    if override := os.environ.get(variable):
        path = Path(override).expanduser()
        if (path / name / "libs.ref" / library).is_dir():
            path = path / name
        return [path.resolve()] if path.is_dir() else []
    candidates = (path for pattern in (name, *patterns) for path in base.glob(pattern) if path.is_dir())
    paths = list(islice(candidates, 17))
    if len(paths) > 16:
        raise ValueError(f"{name}: more than 16 installed PDK roots")
    return sorted({path.resolve() for path in paths})


def pdk_files(root: Path, library: str) -> dict[str, list[Path]]:
    scl = root / "libs.ref" / library
    categories = {
        "liberty": (scl.glob("lib/*.lib"), scl.glob("lib/*.lib.gz")),
        "lef": (scl.glob("lef/*.lef"), scl.glob("techlef/*.tlef"), scl.glob("techlef/*.lef")),
        "drc": (
            root.glob("drc/**/*"),
            root.glob("libs.tech/klayout/drc/**/*"),
            root.glob("libs.tech/klayout/tech/drc/**/*"),
            root.glob("libs.tech/magic/*.tech"),
        ),
    }
    files = {}
    for kind, iterators in categories.items():
        paths = list(islice((path for iterator in iterators for path in iterator), 513))
        if len(paths) > 512:
            raise ValueError(f"{root}: more than 512 {kind} entries")
        files[kind] = sorted({path for path in paths if path.is_file() and
                              (kind != "drc" or path.suffix in (".drc", ".lydrc", ".lym", ".rb", ".py", ".tech"))})
    return files


def pdk_snapshot(name: str, base: Path) -> dict:
    variable, library, _ = PDKS[name]
    roots = {}
    result = {"status": "missing", "library": library, "override_variable": variable,
              "configured_root": os.environ.get(variable), "roots": roots}
    budget = 2 * 1024 * MIB
    try:
        for path in pdk_roots(name, base):
            collateral = {}
            for kind, paths in pdk_files(path, library).items():
                collateral[kind] = {}
                for file in paths:
                    entry = fingerprint(file, min(MAX_HASH_BYTES, budget))
                    budget -= entry["bytes"]
                    collateral[kind][file.relative_to(path).as_posix()] = entry
            roots[str(path)] = collateral
    except (OSError, ValueError, RuntimeError) as error:
        return {**result, "status": "unverified", "error": str(error)}
    if roots:
        result["status"] = "available" if all(all(files.values()) for files in roots.values()) else "unverified"
    return result


def git_snapshot(root: Path) -> dict:
    run = run_process((sys.executable, "./dev", "status", "--json"), root, 30)
    try:
        if run["reason"] or run["stdout_truncated"]:
            raise ValueError(run["reason"] or "dev status output exceeded the capture limit")
        payload = json_object(run["stdout"])
        if "modules" not in payload:
            raise ValueError(payload.get("message", "dev status did not report modules"))
        records = {row["path"]: row for row in payload["modules"]}
        apps = records.pop("apps", None)
        head = apps["head"] if apps else None
        if not head:
            revision = run_process(("git", "rev-parse", "--verify", "HEAD"), root, PROBE_TIMEOUT)
            if revision["exit_code"] == 0 and not revision["reason"]:
                head = revision["stdout"].strip()
        if head:
            return {"status": "recorded", "head": head, "apps": apps, "submodules": records,
                    "dev_status_ok": payload["ok"]}
        return {"status": "unverified", "head": None, "apps": apps, "submodules": records,
                "reason": "dev status did not report the superproject HEAD"}
    except (TypeError, KeyError, ValueError, RecursionError) as error:
        return {"status": "unverified", "head": None, "submodules": {}, "reason": str(error)}


def env_snapshot(root: Path) -> dict:
    machine = os.uname()
    memory = None
    with suppress(ValueError, OSError):
        pages = os.sysconf("SC_PHYS_PAGES")
        if pages > 0:
            memory = pages * os.sysconf("SC_PAGE_SIZE")
    if memory is None and machine.sysname == "Darwin":
        sysctl = run_process(("/usr/sbin/sysctl", "-n", "hw.memsize"), root, PROBE_TIMEOUT)
        if sysctl["exit_code"] == 0 and sysctl["stdout"].strip().isdigit():
            memory = int(sysctl["stdout"].strip())
    with tempfile.TemporaryDirectory(prefix="plan-tracker-probes-") as scratch:
        tools = {name: tool_snapshot(name, root, Path(scratch)) for name in TOOL_PROBES}
    return {
        "schema": ENV_SCHEMA,
        "host": {"os": machine.sysname, "os_release": machine.release, "kernel_version": machine.version,
                 "arch": machine.machine, "cpu_count": os.cpu_count(), "ram_bytes": memory},
        "tools": tools,
        "pdks": {name: pdk_snapshot(name, Path.home() / "pdks") for name in PDKS},
        "git": git_snapshot(root),
    }


# Thresholds in Section 1. Each tuple contains the comparison operator and the
# threshold. The oracle list records which local tools a new comparison needs.
VICTORY_TARGETS = {
    "end_to_end": (("klayout", "magic", "netgen", "opensta", "abc"), {
        "ihp_wall_seconds": ("<", 300), "sky130_wall_seconds": ("<", 550),
        "gf180_wall_seconds": ("<", 500), "speedup": (">=", 10), "rss_reduction": (">=", 3),
        "external_runtime_dependencies": ("==", 0),
    }),
    "layout_xor_and_render": (("klayout",), {
        "xor_wall_seconds": ("<", 1.5), "render_4k_wall_seconds": ("<", 0.3),
        "xor_speedup": (">=", 40), "false_negatives": ("==", 0),
    }),
    "macro_lef_export": (("magic", "klayout", "openroad"), {
        "wall_seconds": ("<", 1.0), "speedup": (">=", 100), "pin_and_obs_errors": ("==", 0),
    }),
    "floating_metal_fill": (("klayout",), {
        "wall_seconds": ("<", 2.0), "speedup": (">=", 30), "density_drc_violations": ("==", 0),
    }),
    "latchup_and_density": (("klayout",), {
        "wall_seconds": ("<", 0.8), "verdict_mismatches": ("==", 0),
    }),
    "power_analysis": (("opensta",), {
        "speedup": (">=", 2), "max_component_error_percent": ("<=", 1.0),
    }),
    "ir_drop_and_em": (("openroad",), {
        "static_wall_seconds": ("<", 3.0), "static_speedup": (">=", 8),
        "max_worst_drop_error_percent": ("<=", 2), "transient_mode": ("==", True),
    }),
    "signoff_sta": (("opensta",), {
        "cppr_error_ps": ("<=", 0.3), "generated_clocks": ("==", True),
        "min_nom_max_rc_corners": ("==", True), "ccs_si_parity": ("==", True),
    }),
    "tight_clock_fmax": (("openroad", "opensta"), {
        "ihp_ss_fmax_mhz": (">=", 51), "sky130_ss_fmax_mhz": (">=", 32),
        "gf180_ss_fmax_mhz": (">=", 17), "hold_violations": ("==", 0),
        "drv_violations": ("==", 0), "beats_librelane_delay4": ("==", True),
    }),
    "def_rc_extraction": (("openroad",), {
        "two_thread_wall_seconds": ("<", 2.2), "speedup": (">=", 1.4),
        "rss_ratio": ("<=", 1.0), "absolute_cap_error_percent": ("<=", 2.5),
        "min_nom_max_rc_corners": ("==", True),
    }),
    "native_lvs": (("netgen", "klayout"), {
        "wall_seconds": ("<", 8), "speedup": (">=", 12), "mutant_detection_percent": ("==", 100),
    }),
    "native_drc_and_antenna": (("klayout", "magic"), {
        "antenna_wall_seconds": ("<", 5), "antenna_speedup": (">=", 30),
        "main_drc_wall_seconds": ("<", 15), "main_drc_speedup": (">=", 18),
        "false_negatives": ("==", 0),
    }),
    "sv_frontend_lint_and_lec": (("sv2v", "verilator", "yosys", "abc"), {
        "sv2v_invocations": ("==", 0), "lint_wall_seconds": ("<", 0.5),
        "lec_wall_seconds": ("<", 8), "renamed_ff_equivalence": ("==", True),
    }),
    "sram_and_osdi": (("magic", "ngspice", "iverilog", "vvp", "openvaf-r"), {
        "magic_and_ngspice_invocations": ("==", 0), "max_delay_and_energy_error_percent": ("<=", 1),
        "sky130_and_gf180_certified": ("==", True), "auto_inference": ("==", True),
    }),
    "zero_python_and_soc_scale": (("klayout", "magic", "netgen", "opensta"), {
        "production_python_lines": ("==", 0), "pulpissimo_closure": ("==", True),
        "openc910_closure": ("==", True),
    }),
}

# Phase-specific hard gates need paired inputs or negative controls. Until a
# verification suite supplies that evidence, successful repo checks cannot pass them.
PHASE_GATES = {
    1: {"layout_xor_parity_and_mutants": ("klayout",), "macro_lef_oracle": ("magic", "klayout", "openroad"),
        "metal_fill": ("klayout",), "latchup_and_density": ("klayout",)},
    2: {"power_parity": ("opensta",), "cppr_and_generated_clocks": ("opensta",),
        "multi_rc_and_crosstalk": ("opensta",), "ccs_high_resistance": ()},
    3: {"spice_oracle": (), "openroad_psm_parity": ("openroad",), "pdn_mutants": ("openroad",)},
    4: {"tight_clock_fmax": ("openroad", "opensta"), "frontend_speedup": ("abc",)},
    5: {"zero_python_flow": (), "sky130_antenna": ("magic", "klayout"), "generalization": ()},
    6: {"extraction": ("openroad",), "hierarchical_extraction": ("magic",),
        "lvs_parity": ("netgen", "klayout"), "lvs_mutants": ("netgen", "klayout")},
    7: {"gds_antenna": ("magic", "klayout"), "main_drc": ("magic", "klayout"),
        "drc_mutants": ("magic", "klayout"), "determinism_and_memory": ()},
    8: {"zero_sv2v": ("sv2v", "abc"), "lint_parity": ("verilator",), "native_lec": ("yosys", "abc")},
    9: {"osdi_qualification": ("ngspice", "openvaf-r"), "sram_multi_pdk": ("magic", "ngspice", "iverilog"),
        "sram_auto_inference": (), "simulation": ("iverilog", "vvp")},
    10: {"auto_macro_placement": (), "full_soc_closure": ("klayout", "magic", "netgen", "opensta"),
         "final_victory_scorecard": ()},
}


def unverified_gate(oracles: tuple[str, ...], missing_tools: set[str], missing_pdks: list[str]) -> dict:
    missing = sorted(missing_tools.intersection(oracles))
    reason = "missing local prerequisites" if missing or missing_pdks else "current verification evidence is required"
    return {"status": "unverified", "reason": reason, "missing_oracles": missing, "missing_pdks": missing_pdks}


def victory_scorecard(baseline: dict, missing_tools: set[str], missing_pdks: list[str]) -> dict:
    ibex = baseline["ibex"]
    ihp = ibex["ihp-sg13g2"]["flows"]["rusteda"]
    runs = baseline["tight_clock"]["runs"]
    clock_runs = {
        "ihp": ("ihp-rusteda-20ns-base-buf4", "ihp-librelane-20ns-delay4"),
        "sky130": ("sky130-rusteda-40ns-delay", "sky130-librelane-40ns-delay4"),
        "gf180": ("gf180-rusteda-65ns-delay-buf3", "gf180-librelane-65ns-delay4-d60"),
    }
    extraction = ibex["ihp-sg13g2"]["two_thread_def_extraction"]
    native_rc, openrcx = (extraction["flows"][name] for name in ("rusteda", "openrcx"))
    native_cap, reference_cap = (extraction["total_cap_pf"][name] for name in ("rustroad", "openrcx"))
    baselines = {
        "end_to_end": {"ihp_wall_seconds": ihp["end_to_end_seconds"]},
        "floating_metal_fill": {"wall_seconds": ibex["gf180mcuD"].get("floating_fill_seconds")},
        "latchup_and_density": {"wall_seconds": round(ihp["external_tool_seconds"]["latchup"] +
                                                     ihp["external_tool_seconds"]["density"], 6)},
        "tight_clock_fmax": {f"{pdk}_ss_fmax_mhz": runs[native]["ss_fmax_mhz"]
                             for pdk, (native, _) in clock_runs.items()},
        "def_rc_extraction": {
            "two_thread_wall_seconds": native_rc["median_wall_seconds"],
            "speedup": round(openrcx["median_wall_seconds"] / native_rc["median_wall_seconds"], 6),
            "rss_ratio": round(native_rc["worst_peak_rss_kib"] / openrcx["worst_peak_rss_kib"], 6),
            "absolute_cap_error_percent": round(abs(native_cap / reference_cap - 1) * 100, 6),
        },
        "native_lvs": {"wall_seconds": ihp["external_tool_seconds"]["lvs"]},
        "native_drc_and_antenna": {"antenna_wall_seconds": ihp["external_tool_seconds"]["antenna"],
                                  "main_drc_wall_seconds": ihp["external_tool_seconds"]["drc"]},
        "sv_frontend_lint_and_lec": {"lec_wall_seconds": ihp["external_tool_seconds"]["logic"]},
    }
    scorecard = {}
    for name, (oracles, targets) in VICTORY_TARGETS.items():
        target = unverified_gate(oracles, missing_tools, missing_pdks)
        metrics = {}
        for key, (comparison, threshold) in targets.items():
            pinned = baselines.get(name, {}).get(key)
            metrics[key] = {"operator": comparison, "target": threshold, "baseline": pinned, "current": None,
                            "baseline_minus_target": None if pinned is None else round(pinned - threshold, 6)}
        scorecard[name] = {**target, "metrics": metrics}
    for pdk, (native, reference) in clock_runs.items():
        metric = scorecard["tight_clock_fmax"]["metrics"][f"{pdk}_ss_fmax_mhz"]
        metric.update(baseline_run=native, reference_run=reference, reference=runs[reference]["ss_fmax_mhz"],
                      baseline_minus_reference=round(metric["baseline"] - runs[reference]["ss_fmax_mhz"], 6))
    return scorecard


def run_check(command: tuple[str, ...], root: Path, memory_mib: int, timeout: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="plan-tracker-check-") as directory:
        stats = Path(directory) / "usage.json"
        measured = (sys.executable, "scripts/measure.py", "--output", str(stats), "--", *command)
        run = run_process(measured, root, timeout, memory_mib)
        usage = {}
        reason = run["reason"]
        try:
            usage = json_object(read_bytes(stats))
        except (OSError, ValueError, RecursionError):
            reason = reason or "check did not produce resource measurements"
    code = usage.get("exit_code", run["exit_code"])
    peak_rss = usage.get("maximum_resident_set_size_kib")
    if peak_rss is not None and peak_rss > memory_mib * 1024:
        reason = reason or "measured peak RSS exceeded the memory limit"
    status = "unverified" if reason else ("passed" if code == 0 else "failed")
    return {
        "command": list(command), "status": status, "reason": reason, "exit_code": code,
        "timed_out": run["reason"] == "timeout", "wall_seconds": usage.get("wall_seconds", run["wall_seconds"]),
        "peak_rss_kib": peak_rss,
        "rss_scope": usage.get("rss_scope"),
        "memory_guard": "sampled_process_group_rss" if sys.platform == "darwin" else "rlimit_address_space",
        "sampled_peak_group_rss_kib": run["sampled_peak_group_rss_kib"],
        "stdout_tail": run["stdout"][-TAIL_BYTES:], "stderr_tail": run["stderr"][-TAIL_BYTES:],
    }


def phase_receipt(root: Path, phase: int, run_checks: bool = False,
                  memory_mib: int = 4096, timeout: int = 600) -> dict:
    baseline = load_baselines(root)
    missing_tools = {name for name in TOOL_PROBES if find_tool(name) is None}
    missing_pdks = []
    for name, (_, library, _) in PDKS.items():
        try:
            paths = pdk_roots(name, Path.home() / "pdks")
            complete = any(all(pdk_files(path, library).values()) for path in paths)
        except (OSError, ValueError, RuntimeError):
            complete = False
        if not complete:
            missing_pdks.append(name)

    commands = {
        "shared": (sys.executable, "./dev", "shared", "--json"),
        "repository_boundaries": (sys.executable, "scripts/check_repository_boundaries.py"),
    }
    if phase == 0:
        commands = {"doctor": (sys.executable, "./dev", "doctor", "--json"), **commands}
    else:
        commands["workspace_check"] = (sys.executable, "./dev", "check", "--json",
                                       "--memory-mib", str(memory_mib), "--timeout", str(timeout))
    checks = {}
    gates = {"baseline_lock": {"status": "passed"}}
    for name, command in commands.items():
        result = (run_check(command, root, memory_mib, timeout) if run_checks
                  else {"command": list(command), "status": "unverified", "reason": "checks were not requested"})
        checks[name] = result
        gates[name] = {"status": result["status"], "reason": result["reason"]}
    gates.update({name: unverified_gate(oracles, missing_tools, missing_pdks)
                  for name, oracles in PHASE_GATES.get(phase, {}).items()})
    statuses = {gate["status"] for gate in gates.values()}
    status = "failed" if "failed" in statuses else ("unverified" if "unverified" in statuses else "passed")
    return {
        "schema": PHASE_SCHEMA, "phase": phase, "status": status,
        "limits": {"memory_mib": memory_mib, "timeout_seconds_per_check": timeout},
        "baseline": baseline, "checks": checks, "gates": gates,
        "local_prerequisites": {"missing_tools": sorted(missing_tools), "missing_pdks": missing_pdks},
        "victory_targets": victory_scorecard(baseline, missing_tools, missing_pdks),
    }


def print_status(directory: Path) -> int:
    invalid = False
    missing = []
    for phase in PHASES:
        path = directory / f"phase-{phase}.json"
        try:
            receipt = json_object(read_bytes(path))
            if receipt.get("schema") != PHASE_SCHEMA or receipt.get("phase") != phase:
                raise ValueError("unexpected schema or phase")
            gate_summary = ", ".join(f"{name}={gate['status']}" for name, gate in sorted(receipt["gates"].items()))
            print(f"Phase {phase}: {receipt['status']} ({gate_summary})")
        except FileNotFoundError:
            missing.append(str(phase))
        except (OSError, ValueError, KeyError, TypeError, AttributeError, RecursionError) as error:
            print(f"Phase {phase}: invalid receipt ({error})")
            invalid = True
    if missing:
        print(f"Phases without receipts: {', '.join(missing)}")
    return int(invalid)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)
    env = subcommands.add_parser("env-snapshot", help="Record host, binaries, PDK fingerprints, and Git revisions")
    env.add_argument("--out", type=Path, default=ROOT / RECEIPT_DIR / "baseline-env.json")
    phase = subcommands.add_parser("phase", help="Write a baseline and phase gate scorecard")
    phase.add_argument("--phase", type=int, choices=PHASES, required=True)
    phase.add_argument("--out", type=Path, help="Defaults to .work/plan-receipts/phase-N.json")
    phase.add_argument("--run-checks", action="store_true", help="Run the available local verification commands")
    phase.add_argument("--memory-mib", type=int, default=4096, help="Per-process address space or sampled macOS RSS cap")
    phase.add_argument("--timeout", type=int, default=600, help="Deadline in seconds per check")
    subcommands.add_parser("status", help="Show the status of saved phase gates")
    args = parser.parse_args(argv)
    if args.command == "status":
        return print_status(ROOT / RECEIPT_DIR)
    try:
        if args.command == "env-snapshot":
            write_receipt(args.out, env_snapshot(ROOT))
            return 0
        if not 256 <= args.memory_mib <= 32768 or not 1 <= args.timeout <= 3600:
            phase.error("memory must be 256..32768 MiB and timeout must be 1..3600 seconds")
        receipt = phase_receipt(ROOT, args.phase, args.run_checks, args.memory_mib, args.timeout)
        write_receipt(args.out or ROOT / RECEIPT_DIR / f"phase-{args.phase}.json", receipt)
        return int(args.run_checks and any(check["status"] != "passed" for check in receipt["checks"].values()))
    except (OSError, ValueError, KeyError, TypeError, RecursionError) as error:
        print(f"plan_tracker: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
