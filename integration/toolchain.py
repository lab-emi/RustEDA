"""Explicit local tool setup for the RustEDA integration flow (stdlib only)."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

SCHEMA = "rusteda.toolchain.v1"

# (tool_key, superproject_module, binary_name, required_for_local_ready, core_flow_engine)
NATIVE_TOOLS = (
    ("flow_driver", "RustEDA", "rusteda", True, False),
    ("rusteda", "RustEDA", "rusteda", False, False),
    ("rustsys", "RustSys", "rustsys", False, True),
    ("ruststa", "RustSTA", "ruststa", False, True),
    ("rustroad", "RustROAD", "rustroad", False, True),
    ("rustrcx", "RustRCX", "rustrcx", False, True),
    ("rustdrc", "RustDRC", "rustdrc", False, True),
    ("rustlvs", "RustLVS", "rustlvs", False, True),
    ("rustlayout", "RustLayout", "rustlayout", False, True),
    ("rustsram", "RustSRAM", "rustsram", False, False),
    ("rustsim", "RustSim", "rustsim", False, False),
    ("rustspice", "RustSpice", "rustspice", False, False),
)

# (tool_key, candidate_binary_names_on_path)
OPTIONAL_EXTERNAL_TOOLS = (
    ("yosys", ("yosys",)),
    ("verilator", ("verilator",)),
    ("opensta", ("sta", "opensta")),
    ("ngspice", ("ngspice",)),
    ("klayout", ("klayout",)),
    ("magic", ("magic",)),
    ("netgen", ("netgen",)),
    ("iverilog", ("iverilog",)),
)


def read_json(path, limit=2*1024**2):
    path = Path(path)
    if not path.is_file() or path.stat().st_size > limit:
        raise ValueError(f"missing or oversized JSON: {path}")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError("JSON byte budget exceeded")
    return json.loads(data)


def digest(path):
    path = Path(path)
    if not path.is_file() or path.stat().st_size > 1024**3:
        raise ValueError(f"missing or oversized file: {path}")
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write_json(path, value):
    path = Path(path); path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=path.name+".")
    try:
        with os.fdopen(fd, "w") as f:
            json.dump(value, f, indent=2, allow_nan=False); f.write("\n"); f.flush(); os.fsync(f.fileno())
        os.replace(tmp, path)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def executable(value):
    if not value:
        return None
    p = Path(value) if Path(value).is_absolute() else Path(shutil.which(str(value)) or value)
    return p.resolve() if p.is_file() and os.access(p, os.X_OK) else None


def _parse_overrides(values):
    overrides = {}
    for value in values:
        if "=" not in value:
            raise ValueError(f"tool override must use NAME=PATH format: {value!r}")
        name, path = value.split("=", 1)
        overrides[name] = path
    return overrides


def _discover_local_build(root, module, binary):
    for profile in ("release", "debug"):
        candidate = root / ".work/target" / module / profile / binary
        resolved = executable(candidate)
        if resolved is not None:
            return resolved
    return None


def _discover_gnu_time(project, override):
    if override is not None:
        return executable(override)
    alias = project / ".work/tools/time"
    if alias.is_file():
        resolved = executable(alias)
        if resolved is not None:
            return resolved
    fallback = None
    for name in ("gtime", "time"):
        found = shutil.which(name)
        if not found:
            continue
        resolved = executable(found)
        if resolved is None:
            continue
        if fallback is None:
            fallback = resolved
        try:
            probe_run = subprocess.run(
                [str(resolved), "-v", "true"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=10,
                check=False,
            )
            if probe_run.returncode == 0:
                return resolved
        except (OSError, subprocess.SubprocessError):
            continue
    return fallback


def verify(lock, *, recovery=False):
    """Cheap pinned file check; strict tools-verify also probes archived OCI/PDK manifests."""
    if lock.get("schema") != SCHEMA or lock.get("status") != "ready":
        raise ValueError("toolchain is not ready; run ./rusteda tools configure")
    errors = []
    for name, spec in lock["programs"].items():
        if recovery and name not in ("flow_driver", "rustlane"):
            continue
        p = executable(spec["path"])
        if p is None or digest(p) != spec["sha256"]:
            errors.append(name)
    for name in (() if recovery else ("tool_manifest", "signoff_manifest")):
        spec = lock.get(name)
        if spec is None:
            if lock.get("mode") != "local":
                errors.append(name)
            continue
        if digest(spec["path"]) != spec["sha256"]:
            errors.append(name)
    if errors:
        raise ValueError("toolchain identity changed: "+", ".join(errors))
    return lock


def probe(root, project, programs, manifest_path):
    out=Path(root)/".work/integration/identity";out.mkdir(parents=True,exist_ok=True)
    work=Path(tempfile.mkdtemp(prefix="probe-",dir=out))
    environment=dict(os.environ,RUSTEDA_GNU_TIME=programs["gnu_time"]["path"])
    checked=subprocess.run([programs["python"]["path"],str(project/"scripts/signoff/manifest.py"),
                            "verify","--manifest",str(manifest_path),"--out",str(work)],
                           cwd=project,env=environment,capture_output=True,text=True,timeout=180)
    identity=read_json(work/"identity.json") if (work/"identity.json").exists() else dict(
        status="unverified",error=checked.stderr[-2000:])
    return checked.returncode==0 and identity["status"]=="verified",identity


def _configure_strict(root, args, project, pins_path, manifest_path, overrides):
    pins = read_json(pins_path)
    allowed = set(pins["tools"]) | {"python", "flow_driver", "rustroad", "podman"}
    unknown = set(overrides) - allowed
    if unknown:
        raise ValueError("unknown tool override: " + ", ".join(sorted(unknown)))
    native_modules = {name: (mod, binary) for name, mod, binary, _, _ in NATIVE_TOOLS}
    programs, aliases, errors = {}, [], []
    for name, spec in pins["tools"].items():
        if "path" not in spec:
            continue
        alias = project / spec["path"]
        candidate = overrides.get(name)
        if not candidate and alias.is_file():
            candidate = str(alias)
        if not candidate and name in native_modules:
            built = _discover_local_build(root, *native_modules[name])
            if built is not None:
                candidate = str(built)
        if not candidate:
            candidate = shutil.which({"gnu_time": "time", "opensta": "sta"}.get(name, name))
        p = executable(candidate)
        if p is None:
            errors.append(f"{name}: unavailable (use --tool {name}=PATH)"); continue
        actual = digest(p)
        if actual != spec["sha256"]:
            errors.append(f"{name}: differs from qualified SHA-256"); continue
        programs[name] = dict(path=str(p), sha256=actual, version=spec.get("version"), qualified_pin_match=True)
        if not alias.exists():
            if alias.is_symlink():
                errors.append(f"{name}: dangling alias; preserve it and resolve explicitly"); continue
            if not alias.is_relative_to(project/".work/tools"):
                errors.append(f"unsafe tool alias {alias}"); continue
            aliases.append((alias, p))
        elif alias.resolve() != p:
            errors.append(f"{name}: existing alias differs; no existing file will be replaced")
    defaults = {
        "python": sys.executable,
        "flow_driver": str(_discover_local_build(root, "RustEDA", "rusteda") or ""),
        "rustroad": str(_discover_local_build(root, "RustROAD", "rustroad") or ""),
        "podman": shutil.which("podman"),
    }
    for name, default in defaults.items():
        p = executable(overrides.get(name) or default)
        if p is None:
            errors.append(f"{name}: unavailable (use --tool {name}=PATH)"); continue
        programs[name] = dict(path=str(p), sha256=digest(p))
    result = dict(schema=SCHEMA, mode="strict_pins", status="unverified", project=str(project), programs=programs,
                  tool_manifest=dict(path=str(pins_path), sha256=digest(pins_path)),
                  signoff_manifest=dict(path=str(manifest_path), sha256=digest(manifest_path)), errors=errors)
    if not errors:
        for alias, target in aliases:
            alias.parent.mkdir(parents=True, exist_ok=True); alias.symlink_to(target)
        valid, result["identity"] = probe(root, project, programs, manifest_path)
        result["status"] = "ready" if valid else "unverified"
    write_json(args.output, result)
    return dict(ok=result["status"] == "ready", mode="strict_pins", status=result["status"],
                configuration=str(args.output), errors=errors, identity=result.get("identity", {}).get("status"))


def _configure_local(root, args, project, pins_path, manifest_path, overrides):
    pins = read_json(pins_path) if pins_path.is_file() else {"tools": {}}
    pin_tools = pins.get("tools", {})
    allowed = (
        {name for name, _, _, _, _ in NATIVE_TOOLS}
        | {name for name, _ in OPTIONAL_EXTERNAL_TOOLS}
        | set(pin_tools)
        | {"python", "gnu_time", "podman", "docker", "container_runtime"}
    )
    unknown = set(overrides) - allowed
    if unknown:
        raise ValueError("unknown tool override: " + ", ".join(sorted(unknown)))

    programs, errors, warnings = {}, [], []
    available_native, missing_native, missing_core_modules = [], {}, []

    # 1. Python (host wrapper)
    py_path = executable(overrides.get("python") or sys.executable)
    if py_path is None:
        errors.append("python: unavailable (use --tool python=PATH)")
    else:
        programs["python"] = dict(path=str(py_path), sha256=digest(py_path))

    # 2. Native RustEDA executables (.work/target/<Module>/{release,debug}/<bin>, alias, or PATH)
    for name, module, binary, required, core_flow in NATIVE_TOOLS:
        override = overrides.get(name)
        if override is not None:
            p = executable(override)
            if p is None:
                errors.append(f"{name}: override path is not executable: {override}")
                continue
        else:
            p = _discover_local_build(root, module, binary)
            if p is None:
                spec = pin_tools.get(name, {})
                if "path" in spec:
                    alias = project / spec["path"]
                    if alias.is_file():
                        p = executable(alias)
            if p is None:
                p = executable(shutil.which(binary))
        if p is None:
            if required:
                errors.append(
                    f"{name}: unavailable — build with "
                    f"`./dev build {module} --release --no-default-features` "
                    f"(or pass --tool {name}=PATH)"
                )
            else:
                build_flag = " --no-default-features" if module in ("RustEDA", "RustSys") else ""
                missing_native[name] = f"./dev build {module} --release{build_flag}"
                if core_flow and module not in missing_core_modules:
                    missing_core_modules.append(module)
            continue
        actual = digest(p)
        entry = dict(path=str(p), sha256=actual)
        if name in pin_tools and "sha256" in pin_tools[name]:
            entry["qualified_pin_match"] = (actual == pin_tools[name]["sha256"])
        programs[name] = entry
        if name != "flow_driver":
            available_native.append(name)

    if missing_core_modules:
        warnings.append(
            "Some native RTL-to-GDS engines are not built yet; build them with: "
            f"./dev build {' '.join(missing_core_modules)} --release --no-default-features --memory-mib 4096 --timeout 600"
        )

    # 3. Optional external host tools (referees, GNU time, container runtimes)
    available_external, missing_optional = [], []

    time_override = overrides.get("gnu_time")
    time_path = _discover_gnu_time(project, time_override)
    if time_override is not None and time_path is None:
        errors.append(f"gnu_time: override path is not executable: {time_override}")
    elif time_path is not None:
        actual = digest(time_path)
        entry = dict(path=str(time_path), sha256=actual)
        if "gnu_time" in pin_tools and "sha256" in pin_tools["gnu_time"]:
            entry["qualified_pin_match"] = (actual == pin_tools["gnu_time"]["sha256"])
        programs["gnu_time"] = entry
        available_external.append("gnu_time")
    else:
        missing_optional.append("gnu_time")

    for rt in ("podman", "docker"):
        rt_override = overrides.get(rt)
        p = executable(rt_override) if rt_override is not None else executable(shutil.which(rt))
        if rt_override is not None and p is None:
            errors.append(f"{rt}: override path is not executable: {rt_override}")
        elif p is not None:
            programs[rt] = dict(path=str(p), sha256=digest(p))
            available_external.append(rt)

    cr_override = overrides.get("container_runtime")
    if cr_override is not None:
        p = executable(cr_override)
        if p is None:
            errors.append(f"container_runtime: override path is not executable: {cr_override}")
        else:
            programs["container_runtime"] = dict(path=str(p), sha256=digest(p), kind=p.name)
            if p.name not in available_external:
                available_external.append("container_runtime")
    elif "podman" in programs:
        programs["container_runtime"] = dict(programs["podman"], kind="podman")
    elif "docker" in programs:
        programs["container_runtime"] = dict(programs["docker"], kind="docker")
    else:
        missing_optional.append("container_runtime (podman/docker)")

    for name, candidates in OPTIONAL_EXTERNAL_TOOLS:
        override = overrides.get(name)
        if override is not None:
            p = executable(override)
            if p is None:
                errors.append(f"{name}: override path is not executable: {override}")
                continue
        else:
            p = None
            spec = pin_tools.get(name, {})
            if "path" in spec:
                alias = project / spec["path"]
                if alias.is_file():
                    p = executable(alias)
            if p is None:
                for cand in candidates:
                    p = executable(shutil.which(cand))
                    if p is not None:
                        break
        if p is None:
            missing_optional.append(name)
            continue
        actual = digest(p)
        entry = dict(path=str(p), sha256=actual)
        if name in pin_tools and "sha256" in pin_tools[name]:
            entry["qualified_pin_match"] = (actual == pin_tools[name]["sha256"])
        programs[name] = entry
        available_external.append(name)

    identity = dict(
        status="local_unpinned",
        note=(
            "Configured with local host binary SHA-256 hashes (no Podman or author overlay paths required). "
            "Pass --strict-pins to verify the archived Linux OCI/overlay signoff manifest."
        ),
    )
    status = "ready" if not errors else "unverified"
    result = dict(
        schema=SCHEMA,
        mode="local",
        status=status,
        project=str(project),
        programs=programs,
        available_native_engines=sorted(available_native),
        missing_native_engines=missing_native,
        available_external_tools=sorted(available_external),
        missing_optional_tools=sorted(missing_optional),
        warnings=warnings,
        errors=errors,
        identity=identity,
    )
    if pins_path.is_file():
        result["tool_manifest"] = dict(path=str(pins_path), sha256=digest(pins_path))
    if manifest_path.is_file():
        result["signoff_manifest"] = dict(path=str(manifest_path), sha256=digest(manifest_path))
    write_json(args.output, result)
    return dict(
        ok=status == "ready",
        mode="local",
        status=status,
        configuration=str(args.output),
        available_native_engines=result["available_native_engines"],
        missing_native_engines=missing_native,
        available_external_tools=result["available_external_tools"],
        missing_optional_tools=result["missing_optional_tools"],
        warnings=warnings,
        errors=errors,
        identity=identity["status"],
    )


def configure(root, args):
    project = (root / "modules/RustROAD").resolve()
    pins_path = project / "fixtures/flow/rtl2gds-tools.json"
    manifest_path = project / "fixtures/flow/signoff-pinned.json"
    overrides = _parse_overrides(args.tool)
    if getattr(args, "strict_pins", False):
        return _configure_strict(root, args, project, pins_path, manifest_path, overrides)
    return _configure_local(root, args, project, pins_path, manifest_path, overrides)


def main(argv=None, root=None):
    root = Path(root or Path(__file__).resolve().parents[1])
    p = argparse.ArgumentParser(prog="rusteda tools", description=__doc__)
    sub = p.add_subparsers(dest="action", required=True)
    conf = sub.add_parser("configure")
    conf.add_argument("--output", type=Path, default=root/".work/integration/toolchain.json")
    conf.add_argument("--tool", action="append", default=[], metavar="NAME=PATH")
    conf.add_argument(
        "--strict-pins",
        action="store_true",
        help="Require exact archived Linux qualification SHA-256 pins and Podman OCI/overlay signoff probe",
    )
    check = sub.add_parser("verify")
    check.add_argument("--config", type=Path, default=root/".work/integration/toolchain.json")
    check.add_argument(
        "--strict-pins",
        action="store_true",
        help="Also probe the archived Linux OCI/overlay signoff manifest (signoff-pinned.json)",
    )
    a = p.parse_args(argv)
    if a.action == "configure":
        return configure(root, a)
    lock = verify(read_json(a.config))
    mode = lock.get("mode")
    legacy_strict = mode is None and lock.get("identity", {}).get("status") == "verified"
    if a.strict_pins or mode == "strict_pins" or legacy_strict:
        manifest = lock.get("signoff_manifest")
        if not manifest:
            raise ValueError("signoff_manifest missing from toolchain configuration")
        valid, identity = probe(root, Path(lock["project"]), lock["programs"], manifest["path"])
        return dict(ok=valid, mode="strict_pins", status="ready" if valid else "unverified",
                    configuration=str(a.config), identity=identity)
    return dict(
        ok=True,
        mode="local",
        status="ready",
        configuration=str(a.config),
        verified_programs=sorted(lock["programs"]),
        identity=dict(
            status="local_verified",
            note="Verified local tool SHA-256 hashes. Pass --strict-pins to probe the archived Linux signoff manifest.",
        ),
    )


if __name__ == "__main__":
    try:
        result = main()
    except (OSError, ValueError, subprocess.SubprocessError) as e:
        result = dict(ok=False, status="unverified", error=str(e))
    print(json.dumps(result))
    raise SystemExit(0 if result["ok"] else 3)
