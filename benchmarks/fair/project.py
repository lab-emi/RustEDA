#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Recover diagnostic measurements from work left before the fixed sweep deadlines."""
from pathlib import Path
from collections import Counter
import json
import re
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / 'scripts'))
from bench_m6_same_host import def_wirelength_and_vias
from release_data import digest, read, require
from release_site import claims, privacy


def corner(log):
    """Recount the check report independently, retaining warnings and incomplete logs."""
    data = log.read_text(errors='replace')
    status = re.search(r'^=== EXIT (-?\d+) ', data, re.M)
    script = log.with_suffix('.tcl')
    code = status and int(status[1])
    stdout = data.partition('--- STDOUT ---')[2].partition('--- STDERR ---')[0]
    request = 'report_check_types -max_slew -max_capacitance -max_fanout -violators'
    result = {'log_sha256': digest(log), 'script_sha256': digest(script),
              'exit_code': code, 'warnings': dict(Counter(re.findall(r'^Warning (\d+):', data, re.M)))}
    for key, check in [('wns_ns', 'max'), ('whs_ns', 'min')]:
        match = re.search(rf'^worst slack {check}\s+([+-]?[0-9.]+)$', stdout, re.M)
        result[key] = float(match[1]) if match else None
    counts = dict(slew_viol=0, cap_viol=0, fanout_viol=0)
    if (code == 0 and request in script.read_text().splitlines()
            and re.search(r'^Group\s+Internal', stdout, re.M) and not re.search(r'^Error\b', data, re.M)):
        headings = {'max slew': 'slew_viol', 'max capacitance': 'cap_viol', 'max fanout': 'fanout_viol'}
        section = None
        for line in stdout.splitlines():
            if line.strip() in headings:
                section = headings[line.strip()]
            if 'VIOLATED' in line:
                require(section is not None, 'unexpected violation report')
                counts[section] += 1
        result['violations'] = counts
    else:
        result['violations'] = None
    return result


def enrich(root, row):
    key, arm, period = row['design'], row['arm'], row['period_ns']
    base = root / f'{key}-{period}'
    work = base / arm
    if row['status'] == 'interrupted':
        require(row['interrupted_files'] == {p.relative_to(work).as_posix(): digest(p)
                                              for p in work.rglob('*') if p.is_file()},
                'interrupted output changed')
    inputs = base / ('librelane.json' if arm == 'librelane' else 'native.json')
    require(digest(inputs) == row['config_sha256'] and digest(base/'design.sdc') == row['sdc_sha256'],
            'changed sweep input')
    for stream in ('stdout', 'stderr'):
        require(digest(work / f'outer.{stream}') == row['cost'][stream+'_sha256'], 'changed process log')
    summary = work/'summary.json'
    if summary.is_file():
        require(digest(summary) == row['raw_sha256'], 'changed stage summary')
    if arm == 'librelane':
        errors = base / 'runs/sweep/error.log'
        row['missing_liberty_option'] = False
        if errors.is_file():
            require(digest(errors) == row['raw_sha256'], 'changed flow error log')
            row['missing_liberty_option'] = '-liberty liberty_file' in errors.read_text(errors='replace')
        else:
            require(row['raw_sha256'] == row['cost']['stdout_sha256'], 'unknown driver log')
        return
    routed = work / ('oss_native' if arm == 'openroad' else 'rusteda_cpu') / key
    check = routed if arm == 'openroad' else work/'rusteda_referee'/key
    if row.get('receipt_sha256'):
        require(digest(routed/'flow-receipt.json') == row['receipt_sha256'], 'changed native receipt')
    if row.get('gds_sha256'):
        gds = (routed / (read(inputs)['top_module'] + '.gds') if arm == 'openroad'
               else routed/'artifacts/export_gds/design.gds')
        require(digest(gds) == row['gds_sha256'], 'changed layout')
    observed = {p.stem[4:]: corner(p) for p in sorted(check.glob('sta_*.log'))
                if re.fullmatch(r'sta_(tt|ff|ss)(_[0-9a-z]+)?\.log', p.name)}
    for name, result in row.get('timing', {}).items():
        require(name in observed and all(observed[name][k] == result[k] for k in ('wns_ns', 'whs_ns')),
                'slack disagrees with stage log')
        counts = observed[name]['violations']
        require(counts and all(result[k] == v for k, v in counts.items()), 'violation report mismatch')
    row['slack_observations'] = observed
    external = ['cec.log', 'klayout_drc_main.log', 'klayout_drc_ant.log', 'klayout_main.log',
                'klayout_lvs_cmd.log', 'klayout_main.lyrdb', 'klayout_ant.lyrdb', 'klayout.lvsdb',
                'magic_drc_ext.log', 'netgen_lvs.log']
    row['reference_files'] = {name: digest(check/name) for name in external if (check/name).is_file()}
    if arm == 'openroad':
        files = ['06_route.log', '06_route.tcl', '07_rcx_ir.log', '08_gds.log', 'pre_repair.drc',
                 'pre_repair.rpt', 'antennas.rpt', 'drt.drc', 'routed.def']
        row['stage_files'] = {name: digest(routed/name) for name in files if (routed/name).is_file()}
        route = ''
        if '06_route.log' in row['stage_files']:
            route = (routed/'06_route.log').read_text(errors='replace')
        nets = re.findall(r'\[INFO ANT-0002\] Found (\d+) net violations\.', route)
        row['antenna_nets'] = [int(n) for n in nets]
        row['repair_warning'] = '[WARNING GRT-0121]' in route
        # A partial clock or reference check never changes the recorded outcome.
        if row.get('gds_sha256') and 'routed.def' in row['stage_files']:
            area = re.search(r'Design area\s+([0-9.]+)\s+u[m\^2]+\s+[0-9.]+%\s+utilization', route)
            wire, vias = def_wirelength_and_vias(routed/'routed.def')
            snapshot = dict(area_um2=float(area[1]) if area else None, wire_um=wire, vias=vias)
            if summary.is_file():
                require(all(row[k] == v for k, v in snapshot.items()), 'route metrics disagree')
            else:
                row['partial_route'] = snapshot


def project(root):
    original = root/'projection.json'
    data = read(original)
    require(data == read(root/'checkpoint.json'), 'unfinished sweep')
    for i, item in enumerate(data.get('continuations', [])):
        count = item['completed_before_stop']
        backup = root / f'checkpoint-{count}.json'
        prefix = read(backup)
        require(digest(backup) == item['checkpoint_sha256'] and prefix['attempts'] == data['attempts'][:count]
                and prefix.get('continuations', []) == data['continuations'][:i]
                and digest(HERE/'resume.py') == item['script_sha256'], 'unverified continuation')
    data['projection_sha256'] = digest(original)
    for row in data['attempts']:
        enrich(root, row)
    body = json.dumps(data, sort_keys=True, indent=2, allow_nan=False)
    privacy(body, 'sweep')
    claims(body, 'sweep')
    return body


if __name__ == '__main__':
    print(project(Path(sys.argv[1])))
