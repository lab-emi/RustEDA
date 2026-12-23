# SPDX-License-Identifier: Apache-2.0
"""Verify the frozen populations and display missing and failed runs beside their costs."""
from collections import Counter
import hashlib
from itertools import groupby
import json
import re

from release_data import digest, local, manifest, numeric, read, require
from score_candidate import canonical_hash


def sha(value):
    return isinstance(value, str) and re.fullmatch('[a-f0-9]{64}', value)


def schedule(plan):
    for i, period in enumerate(plan['periods_ns']):
        for j, name in enumerate(plan['design']):
            arms = plan['arms']
            k = (i+j) % len(arms)
            for arm in arms[k:] + arms[:k]:
                yield name, period, arm


def check_cost(row, deadline):
    cost = row['cost']
    if row['status'] == 'interrupted':
        require(all(cost[k] is None for k in ('exit_code', 'timed_out', 'wall_s', 'user_s',
                                               'system_s', 'peak_rss_bytes'))
                and all(sha(cost[k]) for k in ('stdout_sha256', 'stderr_sha256'))
                and row['raw_sha256'] is None and row['gds_sha256'] is None
                and not (row.get('timing') or row.get('checks') or row.get('post_route_repair'))
                and row['interrupted_files'] and all(sha(v) for v in row['interrupted_files'].values())
                and all(row['interrupted_files']['outer.' + stream] == cost[stream + '_sha256']
                        for stream in ('stdout', 'stderr')), 'interrupted job cannot carry measured costs or a verdict')
        return
    require('interrupted_files' not in row, 'interrupted job promoted')
    elapsed = numeric(cost['wall_s'], 'sweep duration')
    require(elapsed > 0 and sha(cost['stdout_sha256']) and sha(cost['stderr_sha256'])
            and type(cost['exit_code']) is int and type(cost['timed_out']) is bool,
            'missing process record')
    if cost['timed_out']:
        require(row['status'] == 'timeout' and elapsed >= deadline and cost['exit_code'] != 0
                and all(cost[k] is None for k in ('user_s','system_s','peak_rss_bytes')), 'changed timeout')
    else:
        require(row['status'] != 'timeout' and numeric(cost['peak_rss_bytes'], 'sweep memory') > 0
                and numeric(cost['system_s'], 'sweep kernel time') >= 0
                and numeric(cost['user_s'], 'sweep user time') >= 0, 'missing resource use')
    if row['status'] == 'reported':
        require(cost['exit_code'] == 0 and sha(row['raw_sha256']), 'missing summary')


def checks(row):
    results = row.get('checks', {})
    if not results:
        return (None,) * 4
    if row['arm'] == 'openroad':
        drc, lvs, cec = (results[k] for k in ('drc', 'lvs', 'cec'))
    elif 'magic_netgen' in results:
        drc = results['magic_netgen']
        lvs, cec = drc['lvs'], results['yosys_cec']
    else:
        drc, lvs, cec = (results[k] for k in ('klayout_drc', 'klayout_lvs', 'yosys_cec'))
    markers = []
    for what in ('main', 'ant'):
        n = drc[f'drc_{what}_violations']
        rc = drc.get('magic_rc', drc.get(what + '_rc'))
        require(type(n) is int and n >= -1 and type(rc) is int, 'invalid marker count')
        markers.append(n if n >= 0 and rc == 0 else None)
    require(type(lvs['passed']) is bool and type(cec['passed']) is bool
            and type(cec['rc']) is int and (not cec['passed'] or cec['rc'] == 0), 'invalid external verdict')
    if lvs['passed']:
        if row['design'].startswith('sky130_'):
            require(lvs.get('final_result') == 'Circuits match uniquely.'
                    and not lvs.get('has_property_errors')
                    and ('magic_netgen' not in results or drc['netgen_rc'] == 0), 'unconfirmed Netgen match')
        else:
            require(lvs['rc'] == lvs['yosys_rc'] == 0, 'unconfirmed KLayout match')
    return *markers, lvs['passed'], cec['passed']


def check_layout(row):
    data = row.get('partial_route', row)
    for key in ('area_um2', 'wire_um', 'vias'):
        if data.get(key) is not None:
            require(numeric(data[key], key) > 0, 'nonpositive physical measurement')
    require(all(sha(h) for h in row['reference_files'].values()), 'reference output digest')
    if row.get('gds_sha256'):
        require(sha(row['gds_sha256']) and row['sdc_matches'] is True, 'layout or constraint mismatch')
    if row['arm'] == 'native':
        require(row.get('receipt_sha256') or not (row.get('ok') or row.get('coverage')
                                                  or row['status'] == 'reported'), 'no native receipt')
    if row['arm'] == 'native' and row.get('receipt_sha256'):
        coverage = row['coverage']
        fields = ('passed', 'partial', 'skipped', 'missing', 'failed_or_blocked')
        require(sha(row['receipt_sha256']) and type(row['ok']) is bool
                and (row['ok'] or row['status'] != 'reported')
                and all(type(coverage[k]) is int and coverage[k] >= 0 for k in fields)
                and coverage['total'] == sum(coverage[k] for k in fields) == 17
                and (not row['ok'] or (coverage['passed'] == 17 and not row['errors'])),
                'inconsistent native verdict')
    if row['arm'] == 'openroad':
        files = row['stage_files']
        require(all(sha(h) for h in files.values())
                and all(type(n) is int and n >= 0 for n in row['antenna_nets'])
                and (not row.get('gds_sha256') or (row['post_route_repair'] is True
                     and len(row['antenna_nets']) == 2 and {'routed.def','06_route.log','06_route.tcl',
                     'pre_repair.drc','pre_repair.rpt','antennas.rpt'} <= files.keys())),
                'repair evidence')
    if 'partial_route' in row:
        require(row['arm'] == 'openroad' and row['status'] != 'reported' and row.get('gds_sha256')
                and not (row.get('timing') or row.get('checks')), 'partial route promoted')


def check_timing(row):
    observed = row['slack_observations']
    for log in observed.values():
        require(sha(log['log_sha256']) and sha(log['script_sha256'])
                and all(type(n) is int and n > 0 for n in log['warnings'].values()), 'missing corner log')
        if log['violations'] is not None:
            require(log['exit_code'] == 0 and set(log['violations']) == {'slew_viol','cap_viol','fanout_viol'}
                    and all(type(n) is int and n >= 0 for n in log['violations'].values()), 'invalid DRV')
    if not row.get('timing'):
        require(row['status'] != 'reported' and not row.get('checks'), 'missing timing')
        return
    require(row['checks'] and len(row['timing']) == 3 and sha(row['raw_sha256'])
            and set(observed) == set(row['timing']) and set(k[:2] for k in observed) == {'ff','ss','tt'}
            and 'cec.log' in row['reference_files'], 'missing checks or corners')
    checks(row)
    for name, result in row['timing'].items():
        log = observed[name]
        require(log['violations'] and all(result[k] == log[k] for k in ['wns_ns','whs_ns'])
                and all(result[k] == v for k,v in log['violations'].items()), 'corner report mismatch')


def check_attempts(rows, plan):
    expected = list(schedule(plan))
    require(len(rows) == len(expected) == 36 and plan['periods_ns'] == [50, 10, 5]
            and plan['arms'] == ['openroad', 'native', 'librelane']
            and plan['attempts'] == 1 and plan['threads'] == 12 and plan['timeout_s'] == 900,
            'incomplete sweep or changed budget')
    sdcs, configs = {}, {}
    for row, key in zip(rows, expected, strict=True):
        name, period, arm = key
        require((row['design'], row['period_ns'], row['arm']) == key
                and row['score'] is None and row['status'] in {'failed', 'reported', 'timeout', 'interrupted'},
                'changed sweep order or result')
        check_cost(row, plan['timeout_s'])
        require(sha(row['config_sha256']) and sha(row['sdc_sha256'])
                and sdcs.setdefault(key[:2], row['sdc_sha256']) == row['sdc_sha256']
                and configs.setdefault((name, period, arm == 'librelane'), row['config_sha256'])
                == row['config_sha256'], 'mismatched constraint or configuration')
        if arm == 'librelane':
            require(sha(row['raw_sha256']) and type(row['corner_api_error']) is bool
                    and type(row['missing_liberty_option']) is bool and row['sdc_matches'] is None
                    and (row['status'] == 'reported') == (row['cost']['exit_code'] == 0),
                    'incomplete external driver record')
            continue
        check_layout(row)
        check_timing(row)
    require(all(len({sdcs[name,p] for p in plan['periods_ns']}) == 3 for name in plan['design']),
            'clock did not change')


def source_hash(doc):
    """Reconstruct the original runner output before diagnostic enrichment."""
    data = {k: v for k, v in doc.items() if k != 'projection_sha256'}
    added = {'slack_observations', 'reference_files', 'partial_route', 'antenna_nets',
             'repair_warning', 'stage_files', 'missing_liberty_option'}
    data['attempts'] = [{k: v for k, v in r.items() if k not in added} for r in data['attempts']]
    body = json.dumps(data, sort_keys=True, indent=2, allow_nan=False) + '\n'
    return hashlib.sha256(body.encode()).hexdigest()


def check_continuations(doc):
    history = doc.get('continuations', [])
    interrupted = {i for i, row in enumerate(doc['attempts']) if row['status'] == 'interrupted'}
    last = 0
    for i, entry in enumerate(history):
        size = entry['completed_before_stop']
        require(type(size) is int and last < size < len(doc['attempts'])
                and entry['date_utc'] >= doc['date'] and entry['reason'] in ('host-restart', 'supervisor-stopped')
                and entry['script_sha256'] == digest(local('benchmarks/fair/resume.py')),
                'sweep continuation identity')
        prefix = dict(doc, attempts=doc['attempts'][:size])
        if i:
            prefix['continuations'] = history[:i]
        else:
            del prefix['continuations']
        require(source_hash(prefix) == entry['checkpoint_sha256'], 'prior checkpoint changed')
        interrupted.discard(size)
        last = size
    require(not interrupted, 'interruption without a checkpoint')


def check_sweep(doc):
    meta = manifest('catalog')['inputs']['clock_sweep']
    plan = read(local(meta['input_manifest']))
    require(doc['clean'] is True and doc['commit'] == meta['source_commit']
            and re.fullmatch('[a-f0-9]{40}', doc['commit']) and doc['host']
            and sha(doc['projection_sha256']) and doc['projection_sha256'] == meta['raw_sha256'] == source_hash(doc)
            and doc['timer_sha256'] == digest(local('benchmarks/loop/run.py'))
            and digest(local(meta['projection'])) == meta['projection_sha256'], 'sweep provenance')
    files = [local(name) for name in (meta['input_manifest'], meta['runner'], 'benchmarks/fair/yosys',
             'scripts/bench_m6_same_host.py', 'examples/first-chip/expected.json')]
    require(doc['hashes'] == {p.name: digest(p) for p in files}, 'sweep inputs')
    expected = read(files[-1])['processes']
    for key in ('ihp', 'sky130'):
        record = doc['pdk'][key]
        require(record['commit'] == expected[key]['commit'] and sha(record['verification_tree_sha256'])
                and record['pdk_sha256'] == canonical_hash(expected[key]['inputs']), 'sweep PDK')
    for key, names in [('tools', 'LL_DRIVER LL_PYTHON klayout magic netgen openroad pyosys sta verilator yosys yosys-abc'),
                       ('native', 'rustdrc rusteda rustems rustlayout rustlvs rustrcx rustroad ruststa rustsys')]:
        require(set(doc[key]) == set(names.split()) and all(sha(s) for s in doc[key].values()),
                'sweep tool identities')
    check_continuations(doc)
    check_attempts(doc['attempts'], plan)


def diagnostics(row):
    if row['status'] == 'interrupted':
        return 'Host restart during routing'
    if row['arm'] == 'librelane':
        if row['corner_api_error']:
            return 'Unknown command `define_corners`'
        if row['missing_liberty_option']:
            return 'Missing `-liberty` at synthesis'
        return row.get('last_stage') or 'No stage result'
    if row['arm'] == 'native':
        m = row.get('coverage')
        if not m:
            return 'No coverage report'
        names = {
            'sta': 'timing', 'lec': 'LEC', 'lec_routed': 'routed LEC', 'ir_drop': 'IR drop',
            'check_power_grid': 'power grid', 'report_manufacturability': 'summary',
            'drc_antenna': 'antenna',
        }
        detail = ', '.join(names.get(step, step) for step in row['errors'])
        return f"{m['passed']}/{m['total']} passed" + (f' ({detail})' if detail else '')
    nets = row['antenna_nets']
    if len(nets) == 2:
        return f'{nets[0]} → {nets[1]} antenna nets'
    return 'Incomplete antenna check'


def display(value, fmt=''):
    if value is None:
        return '—'
    if type(value) is bool:
        return 'pass' if value else 'fail'
    return format(value, fmt)


def corner_extremes(row):
    logs = list(row.get('slack_observations', {}).values())
    if len(logs) != 3 or any(log['exit_code'] != 0 for log in logs):
        return '—', '—', '—'

    def worst(key):
        if any(log[key] is None for log in logs):
            return '—'
        return display(min(log[key] for log in logs), '.4f')

    counts = [log['violations'] for log in logs]
    drv = '—'
    if all(counts):
        drv = ' / '.join(str(max(c[k] for c in counts)) for k in ('slew_viol','cap_viol','fanout_viol'))
    return worst('wns_ns'), worst('whs_ns'), drv


def tables(rows, headings):
    """Keep the units and header close to each design's nine observations."""
    for i, (design, cases) in enumerate(groupby(rows, key=lambda row: row[0])):
        if i:
            yield ''
        yield '| ' + ' | '.join([design, *headings]) + ' |'
        yield '| ' + ' | '.join(['---'] * (1 + len(headings))) + ' |'
        for _, period, arm, *values in cases:
            yield f'| **{period} ns**<br>{arm} | ' + ' | '.join(values) + ' |'


def render(rows, labels):
    arms = {'openroad': 'OpenROAD recipe', 'native': 'RustEDA', 'librelane': 'LibreLane'}
    plan = read(local(manifest('catalog')['inputs']['clock_sweep']['input_manifest']))
    check_attempts(rows, plan)
    outcome = Counter(row['status'] for row in rows)
    native = [row for row in rows if row['arm'] == 'native']
    failed_sta = sum('sta' in row.get('errors', []) for row in native)
    driver = [row for row in rows if row['arm'] == 'librelane']
    reports = sum(row['arm'] == 'openroad' and row['status'] == 'reported' for row in rows)
    corners = sum(row['corner_api_error'] for row in driver)
    liberty = sum(row['missing_liberty_option'] for row in driver)
    costs, verdicts, physical = [], [], []
    for row in sorted(rows, key=lambda r: (list(labels).index(r['design']), -r['period_ns'],
                                            list(arms).index(r['arm']))):
        label = [labels[row['design']], str(row['period_ns']), arms[row['arm']]]
        cost = row['cost']
        peak = None if cost['peak_rss_bytes'] is None else cost['peak_rss_bytes'] / 2**20
        costs.append(label + [row['status'], display(cost['wall_s'], '.2f'), display(peak, '.0f'),
                              diagnostics(row)])
        markers, antennas, lvs, cec = checks(row)
        verdicts.append(label + [display(v) for v in (markers, antennas, lvs, cec)])
        data = row.get('partial_route', row)
        physical.append(label + [display(data.get('area_um2'), '.1f'), display(data.get('wire_um'), '.1f'),
                                 display(data.get('vias')), *corner_extremes(row)])
    return '\n'.join([
        f"**{len(rows)} attempts** produced {outcome['reported']} reports, {outcome['failed']} failures, "
        f"{outcome['timeout']} timeouts and {outcome['interrupted']} interruption. We assigned no scores.",
        '',
        f"RustEDA failed native timing checks in {failed_sta} of {len(native)} runs. "
        f"LibreLane logged {corners} corner command errors and {liberty} missing Liberty options "
        f"across {len(driver)} runs. The OpenROAD recipe produced {reports} reports. "
        "A report can include negative slack and failed independent checks.",
        '',
        f"Each run used a budget of {plan['threads']} threads and {plan['timeout_s']} seconds. "
        'Wall time covers the outer command, including whatever independent checks it reached. '
        'Peak RSS comes from the same command. A timeout can leave a routed design. '
        'The last column shows OpenROAD antenna nets before and after repair, RustEDA check counts '
        'or a LibreLane diagnostic. RustEDA lists all steps with errors in parentheses. '
        'The summary is the manufacturability report. It adds no check to the denominator. '
        'A dash means unavailable.',
        '',
        *tables(costs, ['Outcome', 'Wall s', 'MiB', 'Diagnostic']),
        '',
        '### Independent checks',
        '',
        'Geometry and antenna columns count KLayout markers for IHP and Magic reports for SKY130A. '
        'Connectivity uses KLayout LVS or Netgen respectively. Yosys checks equivalence between '
        'mapped and routed netlists. That check does not cover RTL to mapped logic.',
        '',
        *tables(verdicts, ['Geometry', 'Antenna', 'LVS', 'Yosys']),
        '',
        '### Layout and timing measurements',
        '',
        'Area is OpenROAD design area or RustEDA non-filler area. '
        'Setup and hold are the lowest OpenSTA slacks in ns across three corners. '
        'The last column shows the largest violation count for each limit across corners. '
        'Different limits can reach their maxima at different corners. '
        'Timeout rows include measurements completed before termination.',
        '',
        *tables(physical, ['Area µm²', 'Wire µm', 'Vias', 'Setup', 'Hold', 'Slew / cap / fanout']),
    ])
