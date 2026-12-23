#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Check unpacked binaries for literal build paths and known embedded assets."""
from __future__ import annotations

import argparse
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import tarfile

from release_data import ROOT, digest, local, manifest, read, require

FONT_PACKAGE = 'epaint_default_fonts-0.37.0'
FONT_LIST = 'third-party/epaint_default_fonts/FONT-SHA256SUMS'
PTX = 'crates/rustspice-backend-cuda-simt/kernels/batch_newton.ptx'


def font_bytes(archive, expected):
    fonts = {}
    with tarfile.open(archive, 'r|gz') as stream:
        for member in stream:
            name = Path(member.name).name
            if name not in expected:
                continue
            require(name not in fonts and member.isfile() and 0 < member.size <= 2_000_000,
                    'duplicate or invalid font')
            body = stream.extractfile(member).read()
            require(sha256(body).hexdigest() == expected[name], 'font digest differs')
            fonts[name] = body
    require(fonts.keys() == expected.keys(), 'font missing from locked archive')
    return fonts


def markers():
    notices = manifest('rights')['notices']

    def checked(repo, name):
        path = local(name, local(repo) if repo != '.' else ROOT)
        require(digest(path) == notices[repo][name], 'changed notice register')
        return path

    registry = read(checked('.', 'third-party/cargo/supplements.json'))
    checksum = registry[FONT_PACKAGE]['archive_sha256']
    cache = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo')) / 'registry/cache'
    archive = next((p for p in cache.glob(f'index.crates.io-*/{FONT_PACKAGE}.crate')
                    if p.is_file() and digest(p) == checksum), None)
    require(archive is not None, 'cache the locked font crate before inspecting binaries')
    lists = {checked('modules/' + repo, FONT_LIST).read_text()
             for repo in ('RustLayout', 'RustROAD', 'RustSchem')}
    require(len(lists) == 1, 'font registers differ')
    lines = lists.pop().splitlines()
    expected = {name: h for h, name in map(str.split, lines)}
    require(len(lines) == len(expected) == 5, 'incomplete font register')
    assets = font_bytes(archive, expected)

    with checked('modules/RustSpice', 'third-party/inputs.csv').open(newline='') as stream:
        hashes = [row['sha256'] for row in csv.DictReader(stream) if row['file'] == PTX]
    body = local('modules/RustSpice/' + PTX).read_bytes()
    require(body and hashes == [sha256(body).hexdigest()], 'unknown PTX input')
    assets[Path(PTX).name] = body
    return assets


def inspect(path, prefixes, assets):
    require(not path.is_symlink() and path.is_file() and 0 < path.stat().st_size <= 256 * 1024**2,
            'expected a regular, nonempty binary of at most 256 MiB')
    data = path.read_bytes()
    hits = []
    for index, prefix in enumerate(prefixes):
        variants = {str(prefix), str(prefix).replace('\\', '/')}
        require(all(len(s) > 1 for s in variants), 'invalid path marker')
        if any(s.encode(enc) in data for s in variants for enc in ('utf-8', 'utf-16le', 'utf-16be')):
            hits.append(index)
    found = sorted(name for name, body in assets.items() if body in data)
    return dict(sha256=sha256(data).hexdigest(), bytes=len(data), path_marker_indexes=hits,
                whole_assets=found, flagged=bool(hits or Path(PTX).name in found))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--prefix', action='append', default=[],
                        help='Additional literal build root, for example on another host')
    parser.add_argument('binary', nargs='+', type=Path)
    args = parser.parse_args()
    roots = [str(Path.home()), str(ROOT), *args.prefix]
    assets = markers()
    results = [inspect(binary, roots, assets) for binary in args.binary]
    print(json.dumps(dict(scope='literal markers only', distribution='hold', results=results)))
    return int(any(item['flagged'] for item in results))


if __name__ == '__main__':
    raise SystemExit(main())
