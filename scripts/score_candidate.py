#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Counter policy for an evaluator that owns the commands, workspaces and reference jobs.

The caller supplies observed process statuses and independent records. Never use
candidate-supplied scores or run the evaluator inside an untrusted job.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re

from release_data import ROOT, digest, local, numeric, read, require

EXPECTED = read(ROOT / 'examples/first-chip/expected.json')
CHECKS = frozenset('''lint lec check_netlist_assigns lec_routed check_disconnected_pins
report_wirelength report_cell_frequency sta power ir_drop check_power_grid drc check_density
drc_main drc_antenna lvs check_latchup'''.split())
FULL = dict(total=len(CHECKS), passed=len(CHECKS), missing=0, failed_or_blocked=0, partial=0,
            skipped=0, skipped_checks=[])


def canonical_hash(record):
    return hashlib.sha256(json.dumps(record, sort_keys=True, allow_nan=False,
                                     separators=(',', ':')).encode()).hexdigest()


def validate_native(exit_code, receipt, report, *, pdk, disabled):
    require(type(exit_code) is int and exit_code == 0, 'nonzero process exit')
    process = EXPECTED['processes'][pdk]
    require(receipt['ok'] is True and receipt['error'] is None and receipt['schema'] == 'rusteda.v1'
            and receipt['command'] == 'rusteda flow run' and receipt['verify_mode'] == 'native'
            and receipt['design_name'] == receipt['top_module'] == 'counter'
            and receipt['pdk'] == process['name'] and receipt['scl'] == process['library']
            and receipt['lint'] is receipt['lec'] is True and receipt['python_subprocesses'] == 0,
            'flow or policy mismatch')
    for key in ('status', 'verdict'):
        require(key not in receipt or receipt[key] in ('passed', 'completed'), 'contradictory status')
    summary = receipt['manufacturability']
    require(summary['ok'] is True and summary['verdict'] == 'passed'
            and report['ok'] is True and report['error'] is None and report['schema'] == 'rusteda.v1'
            and canonical_hash(summary['metrics']) == canonical_hash(report['metrics']) == canonical_hash(FULL),
            'coverage mismatch')
    evidence = report['details']['checks']
    require(evidence.keys() == CHECKS, 'missing or unknown check')
    require([s['step'] for s in receipt['steps']] == EXPECTED['steps'], 'unexpected stage sequence')
    for step in receipt['steps']:
        name = step['step']
        ev = step['evidence']
        require(step['status'] in {'completed', 'cached'} and step['cache_hit'] is (step['status'] == 'cached')
                and ev['verdict'] == 'passed' and ev['error'] is None, f'incomplete step {name}')
        if name in CHECKS:
            require(isinstance(ev['metrics'], dict) and ev['metrics']
                    and canonical_hash(evidence[name]) == canonical_hash(ev), f'empty or conflicting {name}')
    for name in ('lec', 'lec_routed'):
        require(evidence[name]['metrics']['status'] == 'equivalent', f'{name} not proven')
    for name in ('drc_main', 'drc_antenna', 'check_latchup'):
        metrics = evidence[name]['metrics']
        require(metrics['status'] == 'clean' and numeric(metrics['total_violations'], name) == 0
                and numeric(metrics['rules_evaluated'], name) > 0, f'{name} incomplete')
    require(evidence['lvs']['metrics']['status'] == 'pass'
            and numeric(evidence['lvs']['metrics']['mismatches'], 'LVS') == 0, 'layout mismatch')
    corners = evidence['sta']['metrics']
    require(set(corners) == {'ff', 'ss', 'tt'}, 'wrong timing corners')
    for key, corner in corners.items():
        m = corner['metrics']
        require(corner['verdict'] == 'passed' and corner['error'] is None and m['drv_status'] == 'met'
                and all(m[q + '_status'] == 'met' for q in ('max_fanout', 'max_transition', 'max_capacitance'))
                and all(numeric(m[q], q) == 0 for q in ('drv_untimed_pins', 'unevaluated_limit_checks',
                    'violating_endpoints', 'hold_violating_endpoints', 'max_fanout_violating',
                    'max_transition_violating', 'max_capacitance_violating'))
                and numeric(m['constrained_endpoints'], key) > 0
                and numeric(m['unconstrained_endpoints'], key) == disabled, f'incomplete corner {key}')
    length = numeric(evidence['report_wirelength']['metrics']['total_routed_wirelength_um'], 'wire length')
    require(length > 0, 'invalid route length')
    return length


def identity(path):
    """Reproduce the Rust flow's depth-first, byte-ordered workspace identity."""
    budget = 128 * 1024**2
    require(not path.is_symlink(), 'linked artifact')
    if path.is_file():
        require(path.stat().st_size <= budget, 'oversize artifact')
        return dict(sha256=digest(path), bytes=path.stat().st_size, directory=False)
    entries = []
    total = visited = 0

    def visit(folder, depth):
        nonlocal total, visited
        require(depth <= 16 and folder.is_dir(), 'invalid artifact directory')
        children = []
        for item in folder.iterdir():
            visited += 1
            require(visited <= 10000 and not item.is_symlink(), 'unexpected artifact entry')
            children.append(item)
        for item in sorted(children):
            if item.is_dir():
                visit(item, depth + 1)
            else:
                total += item.stat().st_size
                require(item.is_file() and total <= budget, 'invalid workspace file')
                entries.append([str(item.relative_to(path)), identity(item)])

    visit(path, 0)
    raw = json.dumps(entries, separators=(',', ':'), ensure_ascii=False).encode()
    return dict(sha256=hashlib.sha256(raw).hexdigest(), bytes=total, directory=True)


def inspect_artifacts(output, receipt, inputs):
    """Only inspect files below the evaluator-created directory, with paths supplied by the evaluator."""
    require(output.is_absolute() and output.resolve() == output and Path(receipt['output']) == output,
            'unexpected output directory')
    seen = set()
    for step in receipt['steps']:
        name = step['step']
        path = local('steps/' + name + '.receipt.json', output)
        require(Path(step['receipt']) == path, 'wrong receipt path')
        disk = read(path)
        require(disk['kind'] == 'design-step-receipt' and disk['step'] == name
                and disk['status'] == 'completed' and disk['cache_key'] == step['cache_key']
                and re.fullmatch('[a-f0-9]{64}', disk['cache_key'])
                and canonical_hash(disk['evidence']) == canonical_hash(step['evidence']),
                f'wrong step receipt for {name}')
        for file in inputs.keys() & disk['inputs'].keys():
            require(disk['inputs'][file]['sha256'] == inputs[file] == digest(Path(file)),
                    'evaluator input changed')
            seen.add(file)
        if name in CHECKS or name == 'export_gds':
            require(disk['outputs'], f'missing artifacts for {name}')
            for file, key in disk['outputs'].items():
                artifact = local(str(Path(file).relative_to(output)), output)
                require(0 < key['bytes'] and identity(artifact) == key, f'empty or changed artifact for {name}')
    require(seen == inputs.keys(), 'unbound evaluator inputs')
    return digest(local('artifacts/export_gds/design.gds', output))


def evaluate(output, exit_code, *, inputs, policy_hash, observed_policy, pdk, disabled,
             trusted_reference=None, required_references=None):
    """Return a cost in micrometres only with a complete, bound, trusted external result.

    policy_hash covers the evaluator's predeclared recipe, command, tools, decks
    and legal input hashes. observed_policy comes from an independent preflight.
    A caller absent a trusted reference service must leave both optional arguments unset.
    """
    try:
        require(policy_hash == canonical_hash(observed_policy), 'evaluator changed')
        require(inputs and observed_policy['inputs'] == {Path(k).name: v for k, v in inputs.items()}
                and len(inputs) == len(observed_policy['inputs'])
                and observed_policy['pdk'] == pdk and observed_policy['disabled'] == disabled,
                'wrong input or coverage policy')
        receipt = read(local('flow-receipt.json', output))
        report = read(local('manufacturability.json', output))
        length = validate_native(exit_code, receipt, report, pdk=pdk, disabled=disabled)
        layout = inspect_artifacts(output, receipt, inputs)
        if not trusted_reference or not required_references:
            return dict(status='unverified', reason='independent checks unavailable', score=None)
        require(required_references.keys() == {'geometry', 'antenna', 'connectivity', 'timing'}
                and trusted_reference.keys() == required_references.keys(), 'missing independent check')
        for key, identity in required_references.items():
            ref = trusted_reference[key]
            require(set(identity) == {'binary_sha256', 'pdk_sha256', 'deck_sha256'}
                    and all(re.fullmatch('[0-9a-f]{64}', v) for v in identity.values())
                    and ref['identity'] == identity and ref['policy_sha256'] == policy_hash
                    and ref['gds_sha256'] == layout and ref['ok'] is True and ref['status'] == 'passed'
                    and type(ref['exit_code']) is int and ref['exit_code'] == 0
                    and re.fullmatch('[0-9a-f]{64}', ref['report_sha256']), f'unverified {key}')
        return dict(status='eligible', score=length, unit='um', minimize=True)
    except (OSError, KeyError, TypeError, IndexError, ValueError, OverflowError) as error:
        return dict(status='ineligible', score=None, reason=str(error))
