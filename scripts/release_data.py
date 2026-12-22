# SPDX-License-Identifier: Apache-2.0
"""Shared readers for the publication manifests and their immutable inputs."""
from __future__ import annotations

import hashlib
import json
import math
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
FACTS = ROOT / 'facts'
SITE = ROOT / '.work/docs-site'
DOMAIN = 'https://lab-emi.github.io/RustEDA/'


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def local(name, root=ROOT):
    require(isinstance(name, str) and name and '\\' not in name
            and not Path(name).is_absolute() and not set(name.split('/')) & {'', '.', '..'},
            f'invalid relative path {name!r}')
    path = root / name
    require(path.resolve() == path, f'path contains a symlink {name}')
    return path


def pairs(items):
    result = {}
    for key, value in items:
        require(key not in result, f'duplicate key {key}')
        result[key] = value
    return result


def finite(s):
    v = float(s)
    require(math.isfinite(v), 'non-finite number')
    return v


def read(path, size=8_388_608):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= size,
            f'missing or oversized input {path.name}')
    return json.loads(path.read_bytes(), object_pairs_hook=pairs, parse_float=finite, parse_constant=finite)


def manifest(name):
    value = read(local(f'facts/{name}.json'))
    require(value['schema'] == f'rusteda.facts.{name}.v1', f'unknown {name} schema')
    return value


def git(*args, repo=ROOT):
    return subprocess.check_output(['git', *args], cwd=repo, text=True, timeout=60).strip()


def pointer(doc, ref):
    require(ref.startswith('/'), f'invalid pointer {ref}')
    for part in ref[1:].split('/'):
        key = part.replace('~1', '/').replace('~0', '~')
        if isinstance(doc, list):
            require(re.fullmatch('0|[1-9][0-9]*', key), f'invalid index {ref}')
            doc = doc[int(key)]
        else:
            doc = doc[key]
    return doc


def numeric(value, name):
    require(type(value) in (float, int) and math.isfinite(value), f'{name} must be a number')
    return value
