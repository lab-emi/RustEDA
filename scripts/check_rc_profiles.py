#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Verify the RC profile register or rebuild it from four pinned Ciel archives."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory

from release_data import ROOT, digest, local, manifest, read, require

ROAD = ROOT / 'modules/RustROAD'
RCX = ROOT / 'modules/RustRCX'
BUILDER = ROAD / 'scripts/build_rc_profile.py'
FAMILIES = {'sky130': ('sky130A', 'sky130_fd_sc_hd'), 'gf180mcu': ('gf180mcuD', 'gf180mcu_fd_sc_mcu7t5v0')}


def inventory(record):
    version, assets = record['open_pdks'], record['assets']
    require(re.fullmatch('[a-f0-9]{40}', version), 'RC profile revision')
    groups = {f'{family}/{library}.tar.zst': {} for family, (_, cells) in FAMILIES.items()
              for library in ('common', cells)}
    require(assets.keys() == groups.keys(), 'RC archive set')
    for key, entry in assets.items():
        family, name = key.split('/')
        url = f'https://github.com/fossi-foundation/ciel-releases/releases/download/{family}-{version}/{name}'
        require(entry['url'] == url and re.fullmatch('[a-f0-9]{64}', entry['sha256'])
                and 0 < entry['bytes'] < 256 * 1024**2, f'RC archive identity {key}')

    with (RCX / 'third-party/profiles.csv').open() as stream:
        rows = list(csv.DictReader(stream))
    builder_hash = digest(BUILDER)
    for tag in ('sky130', 'gf180'):
        family = 'gf180mcu' if tag == 'gf180' else tag
        variant, cells = FAMILIES[family]
        for corner in ('min', 'nom', 'max'):
            name = f'{tag}-rc-{corner}.json'
            file = RCX / 'fixtures/pdk' / name
            profile = read(file)
            expected = digest(file)
            require(digest(ROAD / 'fixtures/pdk' / name) == expected
                    and profile['pdk_version'] == version and profile['pdk'] == tag
                    and profile['corner'] == corner, f'RC profile identity {name}')
            refs = [row for row in rows if row['profile'] == name]
            require(len(refs) == len(profile['sources']) == (3 if corner == 'nom' else 4),
                    f'RC profile sources {name}')
            for row, source in zip(refs, profile['sources'], strict=True):
                path = row['source_path']
                require(row['pdk_version'] == version and row['profile_sha256'] == expected
                        and row['rustroad_builder'] == profile['generator'] == 'scripts/build_rc_profile.py'
                        and row['inspected_builder_sha256'] == builder_hash
                        and source['path'].endswith('/' + version + '/' + path)
                        and source['role'] == row['role'] and source['sha256'] == row['sha256']
                        and source['bytes'] == int(row['bytes']), f'RC input mismatch {name}')
                require(path.startswith(variant + '/') and re.fullmatch(r'[\w./-]+', path)
                        and '..' not in path and str(Path(path)) == path, 'RC member path')
                group = cells if path.startswith(variant + '/libs.ref/') else 'common'
                members = groups[f'{family}/{group}.tar.zst']
                identity = (source['bytes'], source['sha256'])
                require(members.setdefault(path, identity) == identity, 'RC member identity')
    require(len(rows) == 22 and all(len(files) == (4 if key.endswith('/common.tar.zst') else 1)
                                   for key, files in groups.items()), 'RC input coverage')
    return groups


def materialize(archive, asset, members, root):
    require(archive.stat().st_size == asset['bytes'] and digest(archive) == asset['sha256'],
            f'RC archive checksum {archive.name}')
    pending = set(members)
    # Copy only registered regular files. Never unpack arbitrary paths or links.
    with subprocess.Popen(['zstd', '-qdc', '--', str(archive)], stdout=subprocess.PIPE) as proc:
        with tarfile.open(fileobj=proc.stdout, mode='r|', bufsize=1024**2) as stream:
            for i, member in enumerate(stream):
                require(i < 250000 and stream.offset < 8 * 1024**3, 'RC archive budget')
                if member.name not in members:
                    continue
                size, checksum = members[member.name]
                require(member.name in pending and member.isfile() and member.size == size <= 8 * 1024**2,
                        'RC archive member')
                data = stream.extractfile(member).read()
                require(hashlib.sha256(data).hexdigest() == checksum, 'RC member checksum')
                target = local(member.name, root)
                target.parent.mkdir(parents=True, exist_ok=True)
                with target.open('xb') as f:
                    f.write(data)
                pending.remove(member.name)
        while proc.stdout.read(1024**2):
            pass
        require(proc.wait() == 0 and not pending, 'incomplete RC archive')


def compare(reference, rebuilt, root):
    # Only the absolute source directory moves. Keep all coefficients and input fingerprints.
    before, after = read(reference), read(rebuilt)
    family = 'gf180mcu' if before['pdk'] == 'gf180' else before['pdk']
    prefix = f"{family}/versions/{before['pdk_version']}/"
    for a, b in zip(before['sources'], after['sources'], strict=True):
        relative = Path(b['path']).relative_to(root).as_posix()
        require(relative.startswith(prefix) and a['path'].endswith('/' + relative), 'RC input location')
        b['path'] = a['path']
    require((json.dumps(after, indent=1) + '\n').encode() == reference.read_bytes(),
            f'RC profile changed {reference.name}')


def rebuild(folder, record):
    groups = inventory(record)
    with TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        for key, members in groups.items():
            dest = root / key.split('/')[0] / 'versions' / record['open_pdks']
            materialize(local(key, folder), record['assets'][key], members, dest)
        subprocess.run([sys.executable, str(BUILDER), '--pdk-root', str(root), '--out-dir', str(root)],
                       stdout=subprocess.PIPE, check=True, timeout=60)
        outputs = sorted(root.glob('*-rc-*.json'))
        require(len(outputs) == 6, 'RC profile count')
        for file in outputs:
            compare(RCX / 'fixtures/pdk' / file.name, file, root)
        return {file.name: digest(RCX / 'fixtures/pdk' / file.name) for file in outputs}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archives', type=Path)
    args = parser.parse_args()
    print(json.dumps(rebuild(args.archives.resolve(), manifest('rights')['rc_profiles']), indent=2))
