#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Check already captured first-use receipts. The observer records assistance and setup time separately."""
import argparse
import json
from pathlib import Path

from check import EXPECTED, GDS, STEPS, check_sta, digest, read, require, validate
from release_data import local, numeric


def review(cold, skipped, output, pdk):
    process = EXPECTED['processes'][pdk]
    result = {'pdk': process['name'], 'independent_observation': None, 'runs': {}}
    keys = {}
    for name, file in [('cold', cold), ('skip-lec', skipped), ('restored', local('flow-receipt.json', output))]:
        doc = read(file)
        steps = validate(doc, process, name)
        require(doc['design_name'] == doc['top_module'] == 'counter'
                and type(doc['threads']) is int and doc['threads'] == 2 and doc['device'] == 'auto',
                'different example')
        if name == 'cold':
            require(all(step['cache_hit'] is False for step in steps.values()), 'not a fresh run')
        keys[name] = {key: step['cache_key'] for key, step in steps.items()}
        elapsed = numeric(doc['elapsed_seconds'], 'reported duration')
        require(elapsed >= 0, 'negative duration')
        result['runs'][name] = {
            'receipt_sha256': digest(file),
            'elapsed_seconds': elapsed,
            'checks': doc['manufacturability']['metrics'],
        }
    require(keys['cold'] == keys['restored'], 'restored run differs from the original')
    changed = {k for k in STEPS if keys['cold'][k] != keys['skip-lec'][k]}
    require(changed == {'report_manufacturability'}, 'unexpected cache invalidation')

    # Use paths in a receipt only as labels. Open files solely under the supplied output.
    files = ('counter.sv', 'counter.sdc', f'{pdk}.design.json')
    expected = {**process['inputs'], **{name: EXPECTED['files'][name] for name in files}}
    inputs = set()
    layout = local(GDS, output)
    for step in STEPS:
        record = read(local(f'steps/{step}.receipt.json', output))
        require(record['step'] == step and record['cache_key'] == keys['restored'][step], f'stale {step}')
        inputs.update((Path(file).as_posix(), meta['sha256']) for file, meta in record['inputs'].items())
        if step == 'export_gds':
            outputs = [meta for file, meta in record['outputs'].items() if Path(file).as_posix().endswith('/' + GDS)]
            require(len(outputs) == 1 and layout.stat().st_size == outputs[0]['bytes'] > 0
                    and digest(layout) == outputs[0]['sha256'], 'layout mismatch')
    for name, expected_sha in expected.items():
        require(any(path.endswith('/' + name) and sha == expected_sha for path, sha in inputs),
                f'fixture input changed: {name}')
    sta = local('artifacts/sta', output)
    require(not any(p.is_symlink() for p in sta.glob('command-*')), 'unexpected timing directory symlink')
    check_sta(output, process)
    result['gds_sha256'] = digest(layout)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cold', type=Path, required=True)
    parser.add_argument('--skipped', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--pdk', choices=sorted(EXPECTED['processes']), required=True)
    args = parser.parse_args()
    print(json.dumps(review(args.cold, args.skipped, args.output.resolve(strict=True), args.pdk),
                     sort_keys=True, indent=2))


if __name__ == '__main__':
    main()
