#!/usr/bin/env python3
"""Reject active references to the retired repositories, preserving frozen evidence."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
MAX_FILES = 10_000
MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_TOTAL_BYTES = 256 * 1024 * 1024
MAX_FINDINGS = 256
RETIRED = r"(?:rustlane|rusteda-studio|rustemx)"
BOUNDARY = r"(?=$|[\s/\\\"'`?#<>@]|\.git\b|\.exe\b)"
RULES = {
    "retired_repository": re.compile(
        r"(?:www\.)?github\.com[/:]lab-emi/" + RETIRED + BOUNDARY, re.I),
    "retired_action": re.compile(
        r"\buses\s*:\s*[\"']?lab-emi/" + RETIRED + r"(?:/[^\s@]+)?@", re.I),
    "retired_clone": re.compile(
        r"\bgh\s+repo\s+clone\s+lab-emi/" + RETIRED + BOUNDARY, re.I),
    "retired_checkout": re.compile(r"\bmodules[/\\]" + RETIRED + BOUNDARY, re.I),
    "retired_build_directory": re.compile(r"\btarget[/\\]" + RETIRED + BOUNDARY, re.I),
    "retired_executable": re.compile(
        r"\btarget[/\\](?:debug|release)[/\\]" + RETIRED + BOUNDARY, re.I),
}
PRIVATE_AGENT_PATH = re.compile(
    r"(?:^|/)(?:AGENTS\.md|CLAUDE\.md|HANDOFF\.md|\.cursorrules|SKILL\.md)$|(?:^|/)\.(?:cursor|claude)/|^docs/handoffs/",
    re.I,
)
# The public pointer is the sole exception. No local instruction text is accepted.
GUIDE_SHA256 = "6db1f7b5ec540c88c535a2e27ad7b519e1a4da1719373bb7292855a74e5ed12b"


def public_guide(root: Path, name: str) -> bool:
    if name != "AGENTS.md":
        return False
    path = root / name
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 1024:
        return False
    body = path.read_bytes()
    if hashlib.sha256(body).hexdigest() != GUIDE_SHA256:
        return False
    expected = subprocess.run(["git", "hash-object", "--stdin"], cwd=root, input=body,
                              check=True, capture_output=True, timeout=10).stdout.strip()
    index = subprocess.run(["git", "ls-files", "-s", "--", name], cwd=root,
                           check=True, capture_output=True, timeout=10).stdout.split()
    return index == [b"100644", expected, b"0", b"AGENTS.md"]


LOCAL_MACHINE_PATH = re.compile(r"/(?:Users|home)/(?!(?:user|author|runner|ci)/)[A-Za-z0-9._-]+/")
LOCAL_PATH_SKIP_SUFFIXES = frozenset({".json", ".lock", ".svg", ".html"})
# Exact hashes prevent a future dependency from being hidden in a historical file.
HISTORICAL_SHA256 = {
    "integration/evidence/phase3.json":
        "27d173464495b718f483c6df332eb8011919bb46920dbfa2fcba5893ccccb35e",
    "integration/evidence/closeout-remote.json":
        "035f8210f8aacc9fc0cfd83c3607d1f31aab4ee0c73d81355a8f3fa42aa3b289",
    "apps/docs/flow/verification/flow-results.json":
        "b923049da31679f9cc9bacb32e075d94c8a56faf7185413042b650e6ffbce4fc",
}


def audit(root: Path) -> dict:
    listing = subprocess.run(
        ["git", "ls-files", "--recurse-submodules", "-z"], cwd=root,
        capture_output=True, check=True, timeout=30,
    ).stdout
    if len(listing) > 4 * 1024 * 1024:
        raise ValueError("PATH_BUDGET: Git inventory exceeds 4 MiB")
    names = [p.decode() for p in listing.split(b"\0") if p]
    if len(names) > MAX_FILES:
        raise ValueError("FILE_BUDGET: too many tracked files")
    findings, historical = [], []
    total = 0

    def record(destination: list, row: dict) -> None:
        if len(findings) + len(historical) >= MAX_FINDINGS:
            raise ValueError("FINDING_BUDGET: too many references")
        destination.append(row)

    for name in names:
        path = root / name
        if not path.is_symlink() and not path.exists():
            continue
        if (not name.startswith("modules/") and PRIVATE_AGENT_PATH.search(name)
                and not public_guide(root, name)):
            record(findings, dict(path=name, line=0, rule="private_agent_instructions"))
        for rule, pattern in RULES.items():
            if pattern.search(name):
                record(findings, dict(path=name, line=0, rule=rule))
        if path.is_symlink():
            data = path.readlink().as_posix().encode()
        elif path.is_file():
            size = path.stat().st_size
            total += size
            if size > MAX_FILE_BYTES or total > MAX_TOTAL_BYTES:
                raise ValueError(f"BYTE_BUDGET: {name}")
            with path.open("rb") as stream:
                data = stream.read(MAX_FILE_BYTES + 1)
            if len(data) > MAX_FILE_BYTES:
                raise ValueError(f"BYTE_BUDGET: {name}")
        else:
            continue
        pinned = HISTORICAL_SHA256.get(name)
        frozen = pinned is not None and hashlib.sha256(data).hexdigest() == pinned
        if pinned and not frozen:
            record(findings, dict(path=name, line=0, rule="historical_record_changed"))
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            continue  # Binary evidence and artwork are not dependency declarations.
        if "\0" in text:
            continue
        check_local_path = (
            not name.startswith("modules/")
            and Path(name).suffix.lower() not in LOCAL_PATH_SKIP_SUFFIXES
        )
        for number, line in enumerate(text.splitlines(), 1):
            line = unquote(line.replace(r"\/", "/"))
            for rule, pattern in RULES.items():
                if pattern.search(line):
                    row = dict(path=name, line=number, rule=rule)
                    record(historical if frozen else findings, row)
            if check_local_path and LOCAL_MACHINE_PATH.search(line):
                row = dict(path=name, line=number, rule="local_machine_path")
                record(historical if frozen else findings, row)
    return dict(ok=not findings, scope="tracked root files and initialized submodules",
                files_scanned=len(names), bytes_scanned=total,
                active_dependencies=findings, preserved_historical_references=historical)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args()
    try:
        result = audit(args.root.resolve())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        result = dict(ok=False, error=str(error))
    print(json.dumps(result, indent=2))
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
