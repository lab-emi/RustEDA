#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Make a shareable EMS record from measure.py's two immutable outputs."""
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts'))
from release_data import digest, read, require
from release_site import claims, privacy


def project(folder):
    source, raw = folder / 'projection.json', folder / 'result.json'
    result, doc = read(source), read(raw)
    require(result['raw_sha256'] == digest(raw) and result['module'] == doc['binary']['source_commit']
            and result['binary_sha256'] == doc['binary']['sha256']
            and doc['binary']['source_modified'] is False, 'unbound EMS record')
    require(result['sources'] == doc['sources'] and result['live'] ==
            {k: doc[k] for k, role in doc['sources'].items() if role == 'live'}, 'changed EMS data')
    result.update(source_modified=False, projection_sha256=digest(source))
    for section in result['live'].values():
        for row in section.values():
            if isinstance(row, dict):
                # The stored reference times came from different runs.
                row.pop('speedup_vs_palace_order2', None)
                if 'gpu_attribution' in row:
                    row['gpu_attribution'] = row['gpu_attribution'].replace('pure-Rust CPU', 'CPU')
    text = json.dumps(result, indent=2, allow_nan=False, sort_keys=True)
    privacy(text, 'EMS projection')
    claims(text, 'EMS projection')
    return text


if __name__ == '__main__':
    print(project(Path(sys.argv[1])))
