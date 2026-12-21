#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Audit declared Cargo edges, including renamed, build, dev and target dependencies."""

import json
import os
from pathlib import Path
import subprocess
import sys

try:
    import tomllib
except ModuleNotFoundError:
    # Apple's system python3 can precede a newer interpreter in PATH.
    for directory in os.get_exec_path():
        python = Path(directory) / "python3"
        if python.is_file() and os.access(python, os.X_OK) and not python.samefile(sys.executable):
            if subprocess.run([python, "-c", "import tomllib"], stderr=subprocess.DEVNULL).returncode == 0:
                os.execv(python, [str(python), *sys.argv])
    sys.exit("Python 3.11 or newer is required for tomllib")

ROOT = Path(__file__).resolve().parents[1]
SECTIONS = ("dependencies", "dev-dependencies", "build-dependencies")
SIM = ("rustsim", "rustspice")
UI = ("egui", "eframe", "epaint", "ecolor", "emath", "winit", "gpui", "iced", "slint",
      "ratatui", "crossterm", "rusteda-studio")
GPU = ("wgpu", "metal", "cudarc", "cubecl", "ash", "glow", "rusteda-compute")
ENGINES = SIM + ("rustschem", "rustlayout", "rustroad", "rustdrc", "rustlvs",
                 "ruststa", "rustsys", "rustsram", "rustrcx", "rustems")
FORBIDDEN = {
    "RustSim": ("rustspice",),
    "RustSpice": ("rustsim",),
    "RustEDA-Common": ENGINES + UI + ("wgpu",),
    "RustLayout": ("rustdrc", "rustems"),
}


def manifests():
    for tree in ("apps", "modules"):
        for parent, directories, files in os.walk(ROOT / tree):
            directories[:] = sorted(d for d in directories if not d.startswith(".") and d != "target")
            if "Cargo.toml" in files:
                yield Path(parent) / "Cargo.toml"


def dependencies(manifest):
    for table in (manifest, *manifest.get("target", {}).values()):
        for section in SECTIONS:
            yield from table.get(section, {}).items()
    yield from manifest.get("workspace", {}).get("dependencies", {}).items()


def audit():
    violations = []
    workspaces = {}
    paths = sorted(manifests(), key=lambda path: (len(path.parts), path))
    for path in paths:
        relative = path.relative_to(ROOT)
        try:
            with path.open("rb") as stream:
                manifest = tomllib.load(stream)
        except (OSError, ValueError) as error:
            violations.append({"manifest": relative.as_posix(), "error": str(error)})
            continue
        if "workspace" in manifest:
            workspaces[path.parent] = manifest["workspace"].get("dependencies", {})
        inherited = next((workspaces[p] for p in path.parents if p in workspaces), {})
        if relative.parts[0] == "modules":
            banned = FORBIDDEN.get(relative.parts[1], ())
        elif relative.parts[1:3] == ("crates", "core") and relative.parts[3] in (
            "rusteda-ams-contract", "rusteda-focus",
        ):
            banned = SIM + UI + GPU
        elif relative.parts[1:3] == ("crates", "core") and relative.parts[3] == "rusteda-rf-contract":
            banned = ENGINES + UI + GPU
        else:
            continue
        for key, spec in dependencies(manifest):
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = inherited.get(key, spec)
            package = spec.get("package", key) if isinstance(spec, dict) else key
            if package.lower().startswith(banned):
                violations.append({"manifest": relative.as_posix(), "dependency": package})
    return {"ok": not violations, "checked_manifests": len(paths), "violations": violations}


if __name__ == "__main__":
    report = audit()
    print(json.dumps(report, indent=2))
    sys.exit(0 if report["ok"] else 1)
