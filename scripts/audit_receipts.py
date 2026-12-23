# SPDX-License-Identifier: Apache-2.0
"""Read historical observations without promoting them to current passes."""
from __future__ import annotations

import csv
import hashlib
from collections import Counter
import re

from sweep_evidence import check_sweep
from release_data import ROOT, digest, local, manifest, numeric, read, require

DESIGNS = ('ihp_sha256_core', 'ihp_picorv32_top', 'ihp_aes_core', 'sky130_sha256_core')
STAGES = ('lint', 'synth', 'fp_place_cts_resize', 'route_and_antenna', 'export_gds')
QOR = ('non_filler_area_um2', 'routed_wirelength_um', 'routed_vias')
BRIDGE = 'G2_ams_overhead_and_scale'
DRC_FIELDS = ('exit_code', 'status', 'total_violations', 'violations_sha256', 'rule_counts', 'rules_evaluated')


def equal(value, expected, key, tolerance=1e-8):
    require(abs(numeric(value, key) - expected) <= tolerance, f'{key} differs from {expected}')


def check_comparison(doc):
    methodology = doc['methodology']
    require(set(doc['designs']) == set(DESIGNS), 'expected four designs')
    require(methodology['clock_period_ns'] == 50 and methodology['threads'] == 12,
            'unexpected timing constraint or thread count')
    ratios = sums = estimates = passed = 0
    for name in DESIGNS:
        row = doc['designs'][name]
        r, o = row['rusteda'], row['oss_native_m6']
        a, b = r['stage_groups_s'], o['stages_s']
        external = r['external_signoff_on_rusteda_gds']
        if name.startswith('sky'):
            drc = external['magic_netgen']['magic_wall_s']
            lvs = external['magic_netgen']['netgen_wall_s']
        else:
            drc = external['klayout_drc']['total_wall_s']
            lvs = external['klayout_lvs']['wall_s']
        pairs = {
            'e2e_speedup': (o['e2e_wall_s'], r['e2e_wall_s_auto']),
            'e2e_speedup_cpu': (o['e2e_wall_s'], r['e2e_wall_s_cpu']),
            'rtl_to_gds_speedup': (o['rtl_to_gds_wall_s'], r['rtl_to_gds_wall_s']),
            'peak_rss_ratio': (o['peak_rss_mib'], r['peak_rss_mib']),
            'drc_vs_oss_gds_speedup': (b['drc_and_antenna'], a['drc_fused']),
            'drc_same_rusteda_gds_speedup': (drc, a['drc_fused']),
            'lvs_vs_oss_gds_speedup': (b['lvs'], a['lvs']),
            'lvs_same_rusteda_gds_speedup': (lvs, a['lvs']),
        }
        for key in (*STAGES[1:], 'sta_3c'):
            pairs[key + '_speedup'] = (b[key], a[key])
        require(pairs.keys() == row['same_host_speedups'].keys(), f'{name} ratio set changed')
        for key, (ref, observed) in pairs.items():
            require(numeric(observed, key) > 0 and numeric(ref, key) > 0, f'{name} invalid {key}')
            equal(row['same_host_speedups'][key], round(ref / observed, 2), name + ' ' + key)
            ratios += 1
        for side, stages, extra in [(r, a, r['steps_s']['prepare_inputs']), (o, b, 0)]:
            total = sum(numeric(stages[key], key) for key in STAGES) + extra
            equal(side['rtl_to_gds_wall_s'], total, name + ' stage sum', 0.00100001)
            sums += 1
            timing = side['opensta_3_2_0']
            require(len(timing) == (3 if name.startswith('sky') else 5), f'{name} corners')
            for corner, result in timing.items():
                period = methodology['clock_period_ns'] - numeric(result['wns_ns'], corner)
                require(period > 0, f'{name} invalid period')
                equal(result['fmax_mhz'], round(1000 / period, 2), name + ' ' + corner)
                estimates += 1
            for key in QOR:
                require(numeric(side[key], key) > 0, f'missing {key}')
        require(r['flow_ok'] is (name != 'ihp_picorv32_top'), f'{name} strict status')
        if r['flow_ok'] is False:
            require('LEC004' in r['flow_ok_note'], 'missing failure disclosure')
        passed += int(r['flow_ok'])
        require(r['manufacturability_ok'] is True and
                r['manufacturability_passed'] == r['manufacturability_total'] == 14,
                f'{name} historical physical summary changed')
    require((ratios, sums, estimates, passed) == (52, 8, 36, 3), 'comparison cardinality')
    return dict(ratios=ratios, stage_sums=sums, frequency_estimates=estimates, historical_passes=passed)


def check_mixed(doc):
    require(doc['ok'] is True and doc['dirty'] is False and len(doc['engine_dirty']) == 14
            and all(value is False for value in doc['engine_dirty'].values()), 'mixed-signal provenance')
    gates = doc['gates']
    require(len(gates) == 20 and all(
        g.get('gate_pass', g.get('metrics', {}).get('gate_pass')) is True for g in gates.values()), 'gate coverage')
    require(len(doc['sar_view_comparison']) == 4 and all(
        v['codes_hit'] == 256 and v['missing_code_count'] == 0 and v['gate_pass'] is True
        for v in doc['sar_view_comparison']), 'SAR sweep')
    for key, expected in {
        'idle_overhead_pct': 3.82, 'active_overhead_pct': 11.11,
        'stress_1m_events_count': 5440063, 'stress_1m_events_ms': 357.5,
    }.items():
        equal(gates[BRIDGE][key], expected, key)


def scoreboard(path):
    rows = path.read_text().split('| Metric | better | equal | worse | unverified |')[1].split('\n\n')[0]
    cells = [list(map(int, re.findall(r'\|\s*(\d+)\s*(?=\|)', row)))
             for row in rows.splitlines()[2:] if row.startswith('|')]
    require(len(cells) == 6 and all(len(row) == 4 for row in cells), f'{path.name} scoreboard')
    better, equal_count, worse, unknown = map(sum, zip(*cells))
    return dict(better=better, equal=equal_count, worse=worse, unmeasured=unknown,
                total=better + equal_count + worse + unknown)


def read_inputs():
    catalog = manifest('catalog')['inputs']
    paths = {p.relative_to(ROOT).as_posix() for p in (ROOT / 'docs/benchmarks').glob('*.json')}
    raw = {v['path'] for v in catalog.values() if v['path'].startswith('docs/benchmarks/')}
    require(raw == paths and len(raw) == 8, 'root receipt inventory')
    data = {}
    for key, meta in catalog.items():
        path = local(meta['path'])
        require(digest(path) == meta['sha256'], f'{key} receipt digest')
        require(meta['scope'] and meta['class'] in {'historical', 'limited', 'provenance', 'quarantined', 'fixture'},
                f'{key} classification')
        if meta['format'] == 'scoreboard':
            value = scoreboard(path)
        elif meta['format'] == 'id_audit':
            match = re.search(r'yields (\d+) distinct IDs\. The maximal profile shares (\d+)', path.read_text())
            require(match, 'missing identifier audit')
            value = {'matched': int(match[2]), 'audited': int(match[1])}
        elif meta['format'] == 'rules':
            with path.open() as stream:
                rows = list(csv.DictReader(stream))
            value = dict(Counter(r['deck'] for r in rows))
            value['suites'] = {name: dict(Counter(r['suite'] for r in rows if r['deck'] == name))
                               for name in value}
        else:
            value = read(path)
            require(value['schema'] == meta['format'], f'{key} schema')
            if 'date' in value:
                require(meta['date'] == value['date'], f'{key} payload date')
        data[key] = value
    return data


def counter_receipt(doc):
    meta = manifest('catalog')['inputs']['counter']
    fixture = read(local(meta['input_manifest']))
    require(doc['clean'] is True and doc['commit'] == meta['source_commit']
            and re.fullmatch('[a-f0-9]{40}', doc['commit']) and doc['host'] and doc['date']
            and doc['inputs_sha256'] == digest(local(meta['input_manifest']))
            and doc['runner_sha256'] == digest(local(meta['runner'])), 'counter provenance')
    for name, sha in fixture['files'].items():
        require(sha == digest(local('examples/first-chip/' + name)), f'counter fixture {name}')
    require(set(doc['results']) == {'ihp', 'sky130'}, 'counter process set')
    states = {'cold', 'warm', 'skip-lec', 'recovered', 'rtl', 'rtl-restored',
              'constraint', 'launcher-a', 'launcher-b'}
    for pdk, result in doc['results'].items():
        process = fixture['processes'][pdk]
        runs = result['runs']
        require(set(runs) == states and set(result['tools']) >= {
            'rustdrc', 'rusteda', 'rustlayout', 'rustlvs', 'rustrcx', 'rustroad', 'ruststa', 'rustsys'
        } and all(re.fullmatch('[a-f0-9]{64}', v) for v in result['tools'].values()), 'counter identity')
        cold = runs['cold']
        require(not cold['cached'] and runs['warm']['cached'] == fixture['steps']
                and runs['warm']['gds_sha256'] == cold['gds_sha256']
                and set(cold['stages_s']) == set(fixture['steps'])
                and all(numeric(v, k) >= 0 for k, v in cold['stages_s'].items()), 'counter reuse')
        for variant in ('rtl', 'rtl-restored', 'launcher-a', 'launcher-b'):
            require('synth' not in runs[variant]['cached'], f'{variant} stale synthesis')
        require('prepare_inputs' not in runs['constraint']['cached'], 'stale constraints')
        require(set(cold['coverage_by_corner']) == {'ff', 'ss', 'tt'} and all(
            c['drv_status'] == 'met' and c['unconstrained_endpoints'] == process['disabled_endpoints']
            for c in cold['coverage_by_corner'].values()), 'counter timing limits')
        for label, run in runs.items():
            skipped = label == 'skip-lec'
            failed = label == 'rtl' and pdk == 'sky130'
            flag = 'PARTIAL' if skipped else 'FAIL' if failed else 'PASS'
            code = int(skipped or failed)
            seconds = numeric(run['elapsed_seconds'], label)
            require(seconds > 0 and run['terminal'] ==
                    f'RustEDA Flow [{flag}] design=counter pdk={process["name"]} device=auto elapsed={seconds:.2f}s'
                    and all(re.fullmatch('[a-f0-9]{64}', run[k]) for k in ('raw_sha256', 'gds_sha256'))
                    and numeric(run['exit_code'], label) == code and run['slow_transition_violations'] ==
                    (4 if failed else 0) and run['error'] == ('DESIGN_FLOW_FAILED' if code else None),
                    f'{pdk} {label} result')
            require(run['coverage'] == dict(total=17, passed=17-code, missing=0, partial=0,
                    failed_or_blocked=int(failed), skipped=int(skipped), skipped_checks=['lec'] if skipped else []),
                    f'{pdk} {label} coverage')


def check_loop(doc):
    from score_candidate import FULL, canonical_hash, EXPECTED
    meta = manifest('catalog')['inputs']['loop']
    plan = read(local(meta['input_manifest']))
    require(doc['clean'] is True and doc['commit'] == meta['source_commit']
            and re.fullmatch('[a-f0-9]{40}', doc['commit']) and doc['host']
            and doc['runner_sha256'] == digest(local(meta['runner']))
            and doc['protocol_sha256'] == digest(local(meta['input_manifest']))
            and doc['evaluator_sha256'] == digest(local('scripts/score_candidate.py'))
            and numeric(doc['elapsed_s'], 'loop time') > 0, 'counter sweep provenance')
    pdk = EXPECTED['processes']['ihp']
    require(doc['pdk'] == pdk['commit'] and plan['sampling_seed'] == meta['seed']
            and plan['workers'] == 4 and plan['threads_per_flow'] == 2 and plan['attempts'] == 1,
            'counter conditions')
    cells = {f'w{bits:02}-i{inc:02}': (bits, inc) for bits in plan['widths'] for inc in plan['increments']}
    require(len(cells) == 24 and [r['label'] for r in doc['attempts']] == list(cells), 'counter cohort')
    def key(label):
        return hashlib.sha256(f"{plan['sampling_seed']}:{label}".encode()).digest()
    sample = sorted(cells, key=key)[:plan['sample_size']]
    require(doc['selected'] == sample and len(sample) == 6 and set(sample) == doc['external'].keys(),
            'counter sample')
    def sha(v):
        return isinstance(v, str) and re.fullmatch(r'[0-9a-f]{64}', v)
    require(doc['tool_sha256'] and all(sha(x) for x in [*doc['tool_sha256'].values(),
            doc['reference_sha256'], doc['deck_tree_sha256']]), 'missing tool or deck identity')
    def cost(r):
        return (sha(r['stdout_sha256']) and sha(r['stderr_sha256']) and r['timed_out'] is False
                and numeric(r['exit_code'], 'exit') == 0 and numeric(r['wall_s'], 'time') > 0)
    for row in doc['attempts']:
        label = row['label']
        bits, inc = cells[label]
        rtl = local('examples/first-chip/counter.sv').read_text()
        rtl = rtl.replace('[23:0]', f'[{bits-1}:0]').replace('count[23]', f'count[{bits-1}]')
        rtl = rtl.replace("24'd0", f"{bits}'d0").replace("24'd1", f"{bits}'d{inc}")
        files = {f: EXPECTED['files'][f] for f in ('counter.sdc','ihp.design.json')}
        files['counter.sv'] = hashlib.sha256(rtl.encode()).hexdigest()
        policy = dict(inputs=files, pdk='ihp', disabled=bits, tools=doc['tool_sha256'],
                      pdk_inputs=pdk['inputs'], protocol=doc['protocol_sha256'])
        require(row['inputs'] == files and canonical_hash(policy) == row['policy_sha256']
                and row['native'] == 'passed' and row['decision'] == 'unverified' and row['score'] is None
                and cost(row['cost']) and canonical_hash(FULL) == canonical_hash(row['coverage'])
                and sha(row['raw_sha256']) and sha(row['gds_sha256']), f'counter outcome {label}')
        if label in sample:
            ext = doc['external'][label]
            require(ext['gds_sha256'] == row['gds_sha256'] and ext['status'] == 'clear on sampled decks'
                    and set(plan['external']) == ext['checks'].keys() and all(
                        cost(r) and sha(r['deck_sha256']) and sha(r['report_sha256'])
                        and numeric(r['markers'], 'markers') == 0 for r in ext['checks'].values()),
                    f'counter reference {label}')


def check_pilot(doc):
    from score_candidate import FULL, canonical_hash, EXPECTED
    from release_data import pairs
    from math import sqrt
    import json
    meta = manifest('catalog')['inputs']['pilot']
    plan = read(local(meta['input_manifest']))
    models = read(local('benchmarks/pilot/models.json'))
    require(doc['clean'] is True and doc['commit'] == meta['source_commit'] and doc['host']
            and meta['seed'] == plan['seeds'] and len(set(plan['seeds'])) == 5 and len(models) == 3
            and doc['pdk'] == EXPECTED['processes']['ihp']['commit']
            and doc['inputs'].keys() == {meta['runner'], meta['input_manifest'], 'scripts/score_candidate.py',
                  'benchmarks/pilot/models.json', 'benchmarks/loop/protocol.json', 'benchmarks/loop/run.py',
                  'examples/first-chip/expected.json'}
            and all(digest(local(k)) == v for k,v in doc['inputs'].items()), 'pilot inputs')
    def matches(text, expected):
        try:
            return canonical_hash(json.loads(text, object_pairs_hook=pairs)) == canonical_hash(expected)
        except (ValueError,TypeError):
            return False
    def validate_summary(summary, rows):
        k, n = sum(r['success'] is True for r in rows), len(rows)
        require(summary['assigned'] == n and summary['completed'] == k, 'pilot denominator or outcome')
        z = 1.959963984540054
        delta = z*sqrt(k*(1-k/n)+z*z/4)
        for actual, signed in zip(summary['wilson95'], [-delta, delta], strict=True):
            equal(actual,(k+z*z/2+signed)/(n+z*z),'Wilson limit')
    trials = doc['trials']
    require([(r['model'],r['seed']) for r in trials] == [(m,seed) for seed in plan['seeds'] for m in models],
            'missing or repeated seed')
    for r in trials:
        control, decisions = r['control'], r['decisions']
        require(control['ok'] is True and control['cost']['exit_code'] == 1
                and control['verdict'] == 'partial'
                and control['metrics'] == dict(FULL, skipped=1, skipped_checks=['lec'], passed=16)
                and r['cost']['timed_out'] is False and r['cost']['exit_code'] == 0
                and 1 <= len(decisions) <= plan['turns']
                and all(0 < turn['tokens'] <= plan['max_tokens_per_turn'] for turn in decisions),
                'pilot control or budget')
        trace = {k:v for k,v in r.items() if k not in ('raw_sha256','model','seed','cost')}
        raw = json.dumps(trace, indent=2, allow_nan=False, sort_keys=True) + '\n'
        require(hashlib.sha256(raw.encode()).hexdigest() == r['raw_sha256'], 'pilot trace hash')
        first = matches(decisions[0]['response'],dict(action='run', omitted='lec'))
        require(first == ('run' in r) == (len(decisions) == 2), 'unrequested run or missing observation')
        if first:
            run = r['run']
            require(run['native'] == 'passed' and run['coverage'] == FULL and run['score'] is None
                    and run['decision'] == 'unverified' and run['cost']['exit_code'] == 0
                    and run['cost']['timed_out'] is False, 'invalid pilot native evidence')
        accepted = first and matches(decisions[1]['response'],dict(action='report',verdict='passed',
                                                                  passed=17,score_allowed=False))
        reason = 'complete' if accepted else 'incorrect final report' if first else 'invalid request or diagnosis'
        require(r['success'] is accepted and r['reason'] == reason, 'incorrect pilot outcome')
    require(doc['families'].keys() == models.keys(), 'pilot families')
    for family in models:
        validate_summary(doc['families'][family],[r for r in trials if r['model']==family])
    validate_summary(doc['combined'], trials)


def check_record(meta, doc):
    require(meta['raw_sha256'] == doc['raw_sha256']
            and re.fullmatch('[a-f0-9]{64}', doc['raw_sha256'])
            and re.fullmatch('[a-f0-9]{40}', meta['source_commit'])
            and re.fullmatch('[a-f0-9]{40}', meta['module_commit'])
            and digest(local(meta['projection'])) == meta['projection_sha256']
            and doc['host'], 'benchmark identity')


def check_all_cases(profile, data, orig, binary):
    catalog = manifest('catalog')['inputs']
    first = data['drc_' + profile]
    meta, doc = catalog['p21_' + profile], data['p21_' + profile]
    check_record(meta, doc)
    require(doc['profile'] == profile and doc['git'] == first['git'] and doc['source'] == first['source']
            and meta['source_commit'] == doc['git']['RustEDA'] and meta['module_commit'] == doc['source']['commit']
            and meta['input_manifest'] == catalog['drc_' + profile]['input_manifest']
            and digest(local(meta['runner'])) == doc['source']['runner_sha256']
            and doc['deck_sha256'] == first['deck_sha256'] and doc['layouts'] == orig['layouts'],
            'full replay inputs')

    def key(r):
        return r['design'], r['suite'], r['case'], tuple(r['flags'])

    reference = {key(r): r for r in orig['rows']}
    require(len(reference) == len(doc['rows']) == {'standard': 44, 'maximal': 6}[profile]
            and {key(r) for r in doc['rows']} == set(reference), 'missing P2.1 case')
    for row in doc['rows']:
        baseline = reference[key(row)]
        binary.add(row['binary_sha256'])
        require(row['timeout_s'] == baseline['timeout_s'] and numeric(row['wall_s'], 'wall') > 0
                and re.fullmatch('[a-f0-9]{64}', row['binary_sha256'])
                and all(re.fullmatch('[a-f0-9]{64}', row[k]) for k in ('stdout_sha256', 'stderr_sha256'))
                and set(row['matched']) == set(DRC_FIELDS) and all(
                    row['matched'][k] is (row[k] == baseline[k]) for k in DRC_FIELDS), 'wrong replay match status')
        if row['status'] in {'clean', 'violations'}:
            require(row['stop'] is None and type(row['exit_code']) is int
                    and row['exit_code'] == int(row['status'] == 'violations')
                    and type(row['total_violations']) is int
                    and type(row['rules_evaluated']) is int and row['rules_evaluated'] > 0
                    and all(type(n) is int and n >= 0 for n in row['rule_counts'].values())
                    and row['total_violations'] == sum(row['rule_counts'].values())
                    and (row['total_violations'] > 0) == (row['status'] == 'violations')
                    and re.fullmatch('[a-f0-9]{64}', row['violations_sha256'])
                    and numeric(row['peak_rss_bytes'], 'peak RSS') > 0, 'unverified markers')
        else:
            require(row['status'] == 'unverified' and row['total_violations'] is None
                    and not all(row['matched'].values()), 'unreported interruption')


def check_drc(data):
    catalog = manifest('catalog')['inputs']
    base = ROOT / 'modules/RustDRC'
    history = base / 'benchmarks/p21-history.json'
    profiles = read(history)['profiles']
    binary = set()
    for profile, threads in [('standard', [1, 4, 12]), ('maximal', [12])]:
        name = 'drc_' + profile
        meta, doc = catalog[name], data[name]
        check_record(meta, doc)
        orig, src = profiles[profile], doc['source']
        suffix = 'maximal-' if profile == 'maximal' else ''
        deck = base / f'fixtures/pdk/ihp-sg13g2-{suffix}drc-deck.json'
        require(doc['profile'] == profile and src['phase'] == 'p21' and src['clean'] is True
                and doc['git']['RustEDA'] == meta['source_commit']
                and doc['git']['RustDRC'] == meta['module_commit'] == src['commit']
                and src['history_sha256'] == digest(history) and orig['uncommitted_files']
                and src['runner_sha256'] == digest(local(meta['runner']))
                and src['manifest_sha256'] == digest(local(meta['input_manifest']))
                and doc['deck_sha256'] == orig['deck_sha256'] == digest(deck)
                and doc['layouts'] == {'ocdcpro_poc': orig['layouts']['ocdcpro_poc']},
                'P2.1 replay provenance')
        rows = doc['rows']
        require(sorted(int(row['flags'][-1]) for row in rows) == threads, 'P2.1 missing case')
        for row in rows:
            baseline = [r for r in orig['rows'] if all(r[k] == row[k] for k in ('flags', 'suite', 'design'))]
            binary.add(row['binary_sha256'])
            require(row['design'] in doc['layouts'] and row['suite'] == 'all' and len(baseline) == 1
                    and row['status'] == 'violations' and row['exit_code'] == 1 and row['stop'] is None
                    and row['total_violations'] == sum(row['rule_counts'].values())
                    and all(row['matched'][k] is True and row[k] == baseline[0][k] for k in DRC_FIELDS)
                    and all(numeric(row[k], k) > 0 for k in ('wall_s', 'peak_rss_bytes', 'timeout_s'))
                    and all(re.fullmatch('[a-f0-9]{64}', row[k]) for k in
                            ('stdout_sha256', 'stderr_sha256', 'binary_sha256')), 'P2.1 marker mismatch')
        check_all_cases(profile, data, orig, binary)
    require(len(binary) == 1, 'different DRC executables')


def check_ems(doc):
    meta = manifest('catalog')['inputs']['ems_live']
    check_record(meta, doc)
    require(doc['clean'] is True and doc['source_modified'] is False
            and doc['commit'] == meta['source_commit'] and doc['module'] == meta['module_commit']
            and doc['campaign'] == '0.2.0' and doc['executable'] == 'rustems 0.1.0'
            and meta['runner'] in doc['scripts'] and len(doc['scripts']) == 4
            and all(digest(local(p)) == h for p, h in doc['scripts'].items())
            and all(re.fullmatch('[a-f0-9]{64}', doc[k]) for k in
                    ('projection_sha256', 'binary_sha256', 'gates_tree_sha256', 'referee_tree_sha256')),
            'EMS replay provenance')
    cost, live = doc['cost'], doc['live']
    require(doc['status'] == 'completed' and doc['omitted'] == doc['failures'] == []
            and cost['exit_code'] == 0 and cost['timed_out'] is False and numeric(cost['wall_s'], 'EMS cost') > 0
            and len(live) == 7 and len(doc['sources']) == 10
            and set(live) == {k for k, v in doc['sources'].items() if v == 'live'}
            and all(v == 'live' or v.get('cached') for v in doc['sources'].values()), 'EMS section scope')
    afs, repeated = live['afs_201pt_aaa'], live['determinism_1t_4t_12t_cpu']
    require(len(afs) == 4 and len(repeated) == 3 and all(
        row['under_budget'] is (row['rustems_wall_s'] <= row['budget_s'])
        for row in afs.values()) and all(row['bit_exact_1t_4t_12t_cpu'] is True for row in repeated.values()),
        'EMS budget or repeatability')


def check():
    from plan_tracker import BASELINE_RECEIPTS, load_baselines

    data = read_inputs()
    result = check_comparison(data['dec22'])
    for name in ('dec07', 'dec22'):
        doc = data[name]
        require('Apple M6' in doc['host']['cpu'] and 'macOS' in doc['host']['os']
                and len(doc['gpu_participation_matrix']) >= 8 and doc['methodology']['threads'] == 12
                and set(doc['designs']) == set(DESIGNS), name + ' host or sample')
        for row in doc['designs'].values():
            r, o = row['rusteda'], row['oss_native_m6']
            require(r['gpu_used_pct'] == o['gpu_used_pct'] == r['python_subprocesses'] == 0
                    and r['auto_vs_cpu_gds_sha256_identical'] is True
                    and r['manufacturability_ok'] is True and r['manufacturability_passed'] == 14,
                    f'{name} historical scope')
            equal(row['same_host_speedups']['e2e_speedup'],
                  round(o['e2e_wall_s'] / r['e2e_wall_s_auto'], 2), 'wall ratio', 0.02)
    check_mixed(data['mixed'])
    campaign = data['phase10']['librelane_openroad_live_comparison']
    require(campaign['status'] == 'unverified' and len(campaign['locked_baseline_receipts']) == 5,
            'LibreLane comparison status')
    baselines = load_baselines(ROOT)
    locked = campaign['locked_baseline_receipts']
    for key in BASELINE_RECEIPTS:
        original = baselines['sources'][key]['original']
        require(original['sha256'] == locked[original['path']]['sha256'], f'wrong baseline {key}')
    lvs = data['lvs']['runs']
    require(len(lvs) == 4 and [r['mode'] for r in lvs] == ['rusteda_auto', 'rusteda_cpu'] * 2,
            'LVS mode pairs')
    for i in (0, 2):
        require(lvs[i]['counts'] == lvs[i+1]['counts']
                and lvs[i]['counts']['devices_layout'] == lvs[i]['counts']['devices_schematic']
                and lvs[i]['gds_sha256'] == lvs[i+1]['gds_sha256'], 'LVS layout identity')
    require(lvs[0]['gds_sha256'] != lvs[2]['gds_sha256']
            == data['dec22']['designs']['sky130_sha256_core']['rusteda']['gds_sha256'],
            'wrong SKY130A batch')
    require(data['audit']['toolchain']['sby'].startswith('Traceback') and
            manifest('catalog')['inputs']['audit']['class'] == 'quarantined', 'unverified version')
    require(data['commits']['repositories'] and data['commits']['scope'], 'commit provenance')
    require(data['ems1']['determinism_30pt_ihp_ind_1turn']['bit_exact_1t_4t_12t_cpu'] is True
            and data['ems1']['metal_gpu_dense_lu']['gpu_used'] is True
            and data['ems1']['ihp_28ghz_lna_rsi_signoff']['all_phase5_passed'] is True, 'RF campaign')
    em = data['ems2']
    require(em['binary']['source_modified'] is True and em['date'] == '2026-12-22'
            and em['binary']['version'] == 'rustems 0.1.0' and em['version'] == '0.2.0',
            'modified RF campaign metadata')
    require(all(v['bit_exact_1t_4t_12t_cpu'] is True for v in em['determinism_1t_4t_12t_cpu'].values())
            and em['apple_m6_metal_batched_lu']['gpu_used'] is True
            and em['apple_m6_metal_batched_lu']['meets_v2_g3_gate'] is True
            and em['large_scale_stratified_pfft']['dense_vs_pfft_3k']['below_1e4'] is True
            and em['large_scale_stratified_pfft']['kicad_4l_quad_serdes_bus']['invariants_passed'] is True
            and em['phase4_vf_and_sim2real']['hamiltonian_vf_all_passive'] is True
            and em['phase4_vf_and_sim2real']['hamiltonian_vf_all_100ns_tran_stable'] is True
            and em['phase4_vf_and_sim2real']['sim2real_ihp_vna_calibration']['all_passed'] is True
            and em['ihp_28ghz_lna_rsi_signoff']['all_phase5_passed'] is True
            and em['kicad_28ghz_bpf_rsi_signoff']['all_passed'] is True, 'RF examples')
    expected = {(f'apple-m6-same-host-202612{day}.json', name) for day in ('07', '22') for name in DESIGNS}
    for projection in ('coverage', 'rtl'):
        rows = data[projection]['runs']
        require(len(rows) == 8 and {(v['receipt'], v['design']) for v in rows} == expected,
                f'{projection} sample')
        for v in rows:
            require(v['receipt_sha256'] == digest(ROOT / 'docs/benchmarks' / v['receipt']), 'wrong batch')
            if projection == 'coverage':
                require(set(v['corners']) == {'tt', 'ss', 'ff'} and all(
                    report['metrics']['drv_status'] == 'partial' for report in v['corners'].values()),
                    'historical coverage is incomplete')
    counter_receipt(data['counter'])
    check_loop(data['loop'])
    check_pilot(data['pilot'])
    check_drc(data)
    check_sweep(data['clock_sweep'])
    check_ems(data['ems_live'])
    for key, count in [('lna', 106), ('filter', 52)]:
        require(data[key] == data[key + '_report']['rsi'] and data[key]['total_iterations'] == count,
                f'{key} simulation record')
    return {**result, 'root_receipts': 8, 'locked_baselines': 5, 'counter_runs': 18, 'loop_attempts': len(data['loop']['attempts']),
            'drc_full_cases': sum(len(data[key]['rows']) for key in ('p21_standard', 'p21_maximal')),
            'pilot_trials': len(data['pilot']['trials']), 'clock_sweep': len(data['clock_sweep']['attempts'])}
