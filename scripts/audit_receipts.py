# SPDX-License-Identifier: Apache-2.0
"""Read historical observations without promoting them to current passes."""
from __future__ import annotations

import csv
from collections import Counter
import re

from release_data import ROOT, digest, local, manifest, numeric, read, require

DESIGNS = ('ihp_sha256_core', 'ihp_picorv32_top', 'ihp_aes_core', 'sky130_sha256_core')
STAGES = ('lint', 'synth', 'fp_place_cts_resize', 'route_and_antenna', 'export_gds')
QOR = ('non_filler_area_um2', 'routed_wirelength_um', 'routed_vias')
BRIDGE = 'G2_ams_overhead_and_scale'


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
    for key, count in [('lna', 106), ('filter', 52)]:
        require(data[key] == data[key + '_report']['rsi'] and data[key]['total_iterations'] == count,
                f'{key} simulation record')
    return {**result, 'root_receipts': 8, 'locked_baselines': 5, 'counter_runs': 18}
