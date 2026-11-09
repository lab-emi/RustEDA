#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Import, verify, and overlay exact hash-pinned R20/R21 recipe files.

R20 and R21 pin five recipe inputs in their frozen-input gate records that
differ from the earlier run16 recipe set. Each file is verified against both
SHA-256 and byte length before acceptance; mismatches are rejected without
modifying existing files.

Subcommands:
  import [--source-root DIR]    copy pinned recipe files from a source root
  verify [--manifest FILE]      validate recipe files and optional manifest
  overlay --config IN --output OUT
                                rewrite config files.<role> entries to the
                                verified R20 recipe files
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
from typing import Any

HERE = Path(__file__).resolve().parent
RECIPE_DIR = HERE.parents[1]
REPO = HERE.parents[3]
EVIDENCE = REPO / 'docs/benchmarks/evidence/ibex-20261101'
FROZEN = [EVIDENCE / f'{run}-early-sta/gates/inputs_frozen.json' for run in ('R20', 'R21')]
RECORDED_ROOT = Path('/home/cgao/git/RustEDA')

# Role -> filename in RECIPE_DIR (kept beside run16 inputs pinned by older receipts).
RECIPE: dict[str, str] = {
    'physical': 'native-physical-r20.json',
    'routing': 'native-routing-r20.json',
    'prepare': 'native_frontend_inputs_r20.py',
    'rc_policy': 'rc-estimate-policy-r20.json',
    'contract': 'contract-r20.json',
}
COMPOSED = ('physical', 'routing', 'prepare')
CAP = 1 << 20
_STREAM_CHUNK = 65536
_HAS_FILE_DIGEST = hasattr(hashlib, 'file_digest')

PinRecord = tuple[str, int, list[str]]
_FileKey = tuple[int, int, int, int]
_PINS_CACHE: tuple[tuple[tuple[str, int, int], ...], dict[str, tuple[str, int, tuple[str, ...]]]] | None = None


def fail(text: str) -> None:
    raise SystemExit(f'r20_recipe: {text}')


def _frozen_signature() -> tuple[tuple[str, int, int], ...]:
    sig: list[tuple[str, int, int]] = []
    for path in FROZEN:
        st = os.stat(path)
        sig.append((os.fspath(path), st.st_mtime_ns, st.st_size))
    return tuple(sig)


def pins() -> dict[str, PinRecord]:
    """Return role -> (sha256, bytes, recorded_paths) after checking R20/R21 agreement."""
    global _PINS_CACHE
    sig = _frozen_signature()
    cached = _PINS_CACHE
    if cached is not None and cached[0] == sig:
        return {role: (sha, size, list(paths)) for role, (sha, size, paths) in cached[1].items()}

    merged: dict[str, tuple[str, int, list[str]]] = {}
    for path in FROZEN:
        with open(path, 'rb') as fh:
            files = json.load(fh)['files']
        for role in RECIPE:
            rec = files[role]
            sha, size, rec_path = rec['sha256'], rec['bytes'], rec['path']
            prev = merged.get(role)
            if prev is None:
                merged[role] = (sha, size, [rec_path])
            else:
                if prev[0] != sha or prev[1] != size:
                    fail(f'{role}: R20 and R21 pin different bytes')
                if rec_path not in prev[2]:
                    prev[2].append(rec_path)

    frozen_map = {role: (sha, size, tuple(paths)) for role, (sha, size, paths) in merged.items()}
    _PINS_CACHE = (sig, frozen_map)
    return {role: (sha, size, list(paths)) for role, (sha, size, paths) in frozen_map.items()}


def digest(data: bytes | bytearray | memoryview) -> str:
    return hashlib.sha256(data).hexdigest()


def _stream_sha256(path: Path) -> str:
    with open(path, 'rb') as fh:
        if _HAS_FILE_DIGEST:
            return hashlib.file_digest(fh, 'sha256').hexdigest()
        hasher = hashlib.sha256()
        buf = bytearray(_STREAM_CHUNK)
        view = memoryview(buf)
        while True:
            n = fh.readinto(buf)
            if not n:
                break
            hasher.update(view[:n])
        return hasher.hexdigest()


def _stat_regular(path: Path) -> os.stat_result | None:
    try:
        st = os.stat(path)
    except OSError:
        return None
    return st if stat.S_ISREG(st.st_mode) else None


def _inode_key(st: os.stat_result) -> _FileKey:
    return (st.st_dev, st.st_ino, st.st_mtime_ns, st.st_size)


def identity(path: str | os.PathLike[str]) -> dict[str, Any]:
    target = Path(path)
    st = os.stat(target)
    return {
        'path': os.fspath(target.resolve()),
        'sha256': _stream_sha256(target),
        'bytes': st.st_size,
    }


def _check_with_cache(
    path: Path,
    pin: PinRecord,
    verified_inodes: dict[_FileKey, str] | None = None,
) -> tuple[str, _FileKey | None]:
    st = _stat_regular(path)
    if st is None:
        return 'missing', None
    size = st.st_size
    if size > CAP or size != pin[1]:
        return 'mismatch', None
    key = _inode_key(st)
    if verified_inodes is not None:
        cached_sha = verified_inodes.get(key)
        if cached_sha is not None:
            return ('match' if cached_sha == pin[0] else 'mismatch'), key
    sha = _stream_sha256(path)
    if verified_inodes is not None:
        verified_inodes[key] = sha
    return ('match' if sha == pin[0] else 'mismatch'), key


def check(role: str, path: Path, pin: PinRecord) -> str:
    """Return 'match', 'missing', or 'mismatch' for a recipe candidate."""
    _ = role
    status, _ = _check_with_cache(path, pin)
    return status


def _write_atomic(dest: Path, data: bytes) -> None:
    fd, tmp_name = tempfile.mkstemp(prefix=f'.{dest.name}.', suffix='.tmp', dir=dest.parent)
    try:
        with os.fdopen(fd, 'wb') as fh:
            fh.write(data)
        os.replace(tmp_name, dest)
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


def import_files(source_root: Path, recipe_dir: Path, roles: list[str] | tuple[str, ...]) -> dict[str, str]:
    table = pins()
    report: dict[str, str] = {}
    for role in roles:
        pin = table[role]
        expected_sha, expected_size, recorded_paths = pin
        dest = recipe_dir / RECIPE[role]
        state = check(role, dest, pin)
        if state == 'match':
            report[role] = 'already present'
            continue
        if state == 'mismatch':
            fail(f'{dest} exists with other bytes; refusing to overwrite')

        tried: list[str] = []
        imported = False
        for recorded in recorded_paths:
            source = source_root / Path(recorded).relative_to(RECORDED_ROOT)
            st = _stat_regular(source)
            if st is None:
                tried.append(f'{source} (missing)')
                continue
            if st.st_size != expected_size:
                tried.append(f'{source} ({st.st_size} B, pinned {expected_size} B)')
                continue
            data = source.read_bytes()
            actual_sha = digest(data)
            if actual_sha != expected_sha:
                tried.append(f'{source} (sha256 {actual_sha}, pinned {expected_sha})')
                continue
            _write_atomic(dest, data)
            report[role] = f'imported from {source}'
            imported = True
            break
        if not imported:
            report[role] = 'not imported: ' + '; '.join(tried)
    return report


def verify(recipe_dir: Path, manifest: Path | None = None) -> dict[str, Any]:
    table = pins()
    verified_inodes: dict[_FileKey, str] = {}
    report: dict[str, str] = {}
    for role, name in RECIPE.items():
        status, _ = _check_with_cache(recipe_dir / name, table[role], verified_inodes)
        report[role] = status

    ok = all(state == 'match' for state in report.values())
    result: dict[str, Any] = {'recipe': report}
    if manifest is not None:
        with open(manifest, 'rb') as fh:
            files = json.load(fh)['files']
        composed: dict[str, str] = {}
        for role in RECIPE:
            if role not in files:
                if role in COMPOSED:
                    composed[role] = 'absent'
                continue
            rec = files[role]
            pin = table[role]
            if rec['sha256'] != pin[0] or rec['bytes'] != pin[1]:
                composed[role] = 'mismatch'
                continue
            status, _ = _check_with_cache(Path(rec['path']), pin, verified_inodes)
            composed[role] = 'match' if status == 'match' else 'mismatch'
        result['manifest'] = composed
        ok = ok and all(state == 'match' for state in composed.values())
    result['ok'] = ok
    return result


def overlay(config: dict[str, Any], recipe_dir: Path) -> dict[str, Any]:
    table = pins()
    files = config['files']
    for role, name in RECIPE.items():
        if role not in files:
            continue
        pin = table[role]
        path = recipe_dir / name
        st = _stat_regular(path)
        if st is None or st.st_size > CAP or st.st_size != pin[1]:
            fail(f'{path} is not the pinned R20 {role}; run import first')
        sha = _stream_sha256(path)
        if sha != pin[0]:
            fail(f'{path} is not the pinned R20 {role}; run import first')
        files[role] = {
            'path': os.fspath(path.resolve()),
            'sha256': sha,
            'bytes': st.st_size,
        }
    return config


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('command', choices=['import', 'verify', 'overlay'])
    parser.add_argument('--recipe-dir', type=Path, default=RECIPE_DIR)
    parser.add_argument('--source-root', type=Path, default=RECORDED_ROOT)
    parser.add_argument('--role', action='append', choices=sorted(RECIPE))
    parser.add_argument('--manifest', type=Path)
    parser.add_argument('--config', type=Path)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args(argv)

    if args.command == 'import':
        report = import_files(args.source_root, args.recipe_dir, args.role or list(RECIPE))
        print(json.dumps(report, indent=2))
        return 0 if all(not state.startswith('not imported') for state in report.values()) else 1
    if args.command == 'verify':
        result = verify(args.recipe_dir, args.manifest)
        print(json.dumps(result, indent=2))
        return 0 if result['ok'] else 1
    if args.config is None or args.output is None:
        fail('overlay needs --config and --output')
    with open(args.config, 'rb') as fh:
        config = json.load(fh)
    updated = overlay(config, args.recipe_dir)
    args.output.write_text(json.dumps(updated, indent=2) + '\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
