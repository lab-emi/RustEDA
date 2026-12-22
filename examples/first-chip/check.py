#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Exercise the shipped counter with an installed CLI. No implicit downloads or cached examples."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
from release_data import digest, git, numeric, read, require

EXPECTED = read(HERE / 'expected.json')
CLI = Path(os.environ.get('RUSTEDA_TEST_CLI', ROOT / '.work/target/RustEDA/release/rusteda')).resolve()
STEPS = EXPECTED['steps']
REQUIRED = {'synth', 'resize', 'lec', 'lint', 'lec_routed', 'sta', 'drc_main', 'drc_antenna', 'lvs',
            'route', 'export_gds', 'report_manufacturability'}
GDS = 'artifacts/export_gds/design.gds'


def verify_fixture(pdk):
    process = EXPECTED['processes'][pdk]
    for name, sha in EXPECTED['files'].items():
        require(digest(HERE / name) == sha, f'{name} differs from the checked fixture')
    config = read(HERE / f'{pdk}.design.json')
    require(config['schema'] == 'rusteda.design.v1' and config['pdk'] == pdk
            and config['design_name'] == config['top_module'] == 'counter'
            and config['rtl_files'] == ['counter.sv'] and config['sdc'] == 'counter.sdc'
            and config['clock_period_ns'] == 10 and config['threads'] == 2
            and all(config[k] is True for k in ('resize', 'lint', 'lec')), 'wrong counter recipe')
    require(EXPECTED['checks'] == 17 and len(STEPS) == len(set(STEPS)) and REQUIRED <= set(STEPS)
            and len(process['inputs']) == 11, 'incomplete fixture')
    require(CLI.is_file() and os.access(CLI, os.X_OK), 'build the RustEDA CLI first')
    for command in ('schema', 'steps'):
        doc = json.loads(subprocess.check_output([CLI, 'flow', command], timeout=15))
        require(doc['ok'] is True and doc['schema'] == 'rusteda.v1', f'flow {command} failed')
        if command == 'schema':
            require(doc['config_schema'] == config['schema'] and any(
                p['name'] == process['name'] and pdk in p['aliases']
                and p['default_scl'] == process['library'] for p in doc['pdks']), f'unknown PDK {pdk}')
        else:
            require(REQUIRED <= {s['id'] for s in doc['steps']}, 'required CLI stages missing')


def preflight(command, process):
    run = subprocess.run([*command, '--dry-run'], capture_output=True, timeout=60)
    if run.returncode:
        raise ValueError(f'preflight failed, check companion binaries and PDK_ROOT. '
                         f'{(run.stderr or run.stdout)[:600].decode(errors="replace")}')
    plan = json.loads(run.stdout)
    require(plan['ok'] is True and plan['pdk'] == process['name'] and plan['scl'] == process['library']
            and [s['id'] for s in plan['steps'] if s['selected']] == STEPS, 'unexpected plan')
    base = Path(plan['pdk_assets']['root'])
    for name, sha in process['inputs'].items():
        require((base / name).is_file() and digest(base / name) == sha,
                f'wrong PDK input {name}, expected {process["provider"]} {process["commit"]}')
    paths = {Path(item['path']) for step in plan['steps'] for item in step['inputs']}
    require({str(p.relative_to(base)) for p in paths if p.is_relative_to(base)} == process['inputs'].keys(),
            'the set of PDK inputs changed')
    return plan['tools']


def validate(receipt, process, label):
    skipped = label == 'skip-lec'
    slew = label == 'rtl' and process['name'] == 'sky130A'
    rejected = skipped or slew
    require(receipt['ok'] is (not rejected) and receipt['schema'] == 'rusteda.v1'
            and receipt['command'] == 'rusteda flow run' and receipt['verify_mode'] == 'native'
            and receipt['pdk'] == process['name'] and receipt['scl'] == process['library']
            and receipt['lint'] is receipt['lec'] is True and receipt['python_subprocesses'] == 0,
            'unexpected flow verdict or configuration')
    require([s['step'] for s in receipt['steps']] == STEPS, 'missing, reordered or duplicate stage')
    steps = {s['step']: s for s in receipt['steps']}
    for name, s in steps.items():
        if skipped and name == 'lec':
            require(s['status'] == 'skipped', 'LEC omission hidden')
        elif skipped and name == 'report_manufacturability':
            require(s['status'] == s['evidence']['verdict'] == 'partial', 'expected incomplete coverage')
        elif slew and name in ('sta', 'report_manufacturability'):
            require(s['status'] == s['evidence']['verdict'] == 'failed', 'missing timing failure')
        else:
            require(s['status'] in {'cached', 'completed'} and s['evidence']['verdict'] == 'passed'
                    and s['cache_hit'] is (s['status'] == 'cached'), f'incomplete step {name}')
    summary = receipt['manufacturability']
    verdict = 'partial' if skipped else 'failed' if slew else 'passed'
    require(summary['ok'] is (not rejected) and summary['verdict'] == verdict,
            'incorrect physical verdict')
    metrics = summary['metrics']
    target = dict(total=17, passed=17 - int(rejected), skipped=int(skipped), missing=0, partial=0,
                  failed_or_blocked=int(slew), skipped_checks=['lec'] if skipped else [])
    require(metrics == target and all(type(metrics[k]) is type(v) for k, v in target.items()),
            'wrong coverage counts')
    if rejected:
        require(receipt['error']['code'] == 'DESIGN_FLOW_FAILED', 'wrong negative control')
    else:
        require(receipt['error'] is None, 'unexpected diagnostic')
    corners = steps['sta']['evidence']['metrics']
    require(set(corners) == {'ff', 'ss', 'tt'}, 'wrong corner set')
    for name, corner in corners.items():
        m = corner['metrics']
        if slew and name == 'ss':
            require(corner['verdict'] == 'failed' and m['drv_status'] == 'violated'
                    and m['max_transition_violating'] == 4 and m['violating_endpoints'] == 0
                    and m['hold_violating_endpoints'] == 0, 'changed slow-corner diagnostic')
            continue
        require(corner['verdict'] == 'passed' and m['drv_status'] == 'met'
                and m['unconstrained_endpoints'] == process['disabled_endpoints']
                and m['unevaluated_limit_checks'] == m['drv_untimed_pins'] == 0,
                f'timing coverage changed at {name}')
    return steps


def check_sta(output, process):
    scopes = []
    for path in sorted((output / 'artifacts/sta').glob('command-*/stdout.log')):
        doc = read(path)
        if 'completeness' in doc and 'unconstrained_by_reason' in doc['completeness']:
            scopes.append(doc['completeness'])
    require(len(scopes) >= 3, 'missing timing scope')
    for scope in scopes:
        require(scope['unconstrained_by_reason'].get('disabled', 0) == process['disabled_endpoints']
                and scope['unchecked_pulse_width_pins'] == process['unchecked_pulse_width_pins'],
                'timing exclusions changed')


def exercise(pdk, run_dir):
    run_dir.mkdir()
    process = EXPECTED['processes'][pdk]
    config = run_dir / f'{pdk}.design.json'
    rtl, sdc = run_dir/'counter.sv', run_dir/'counter.sdc'
    for path in (config, rtl, sdc):
        shutil.copyfile(HERE / path.name, path)
    output = run_dir / 'output'
    command = [CLI, 'flow', 'run', '--config', config, '--output', output, '--verify', 'native']
    tools = preflight(command, process)
    results = {}
    previous = {}

    def run(label, *options, changed=None):
        banner = 'PARTIAL' if label == 'skip-lec' else 'FAIL' if label == 'rtl' and pdk == 'sky130' else 'PASS'
        negative = banner != 'PASS'
        done = subprocess.run([*command, '--format', 'text', *options], capture_output=True, timeout=180)
        (run_dir / f'{label}.log').write_bytes(done.stdout + done.stderr)
        require(done.returncode == int(negative),
                f'{pdk} {label} exit {done.returncode}. Inspect {label}.log and flow-receipt.json')
        source = output / 'flow-receipt.json'
        receipt = read(source)
        shutil.copyfile(source, run_dir / f'{label}.json')
        steps = validate(receipt, process, label)
        hits = [k for k, step in steps.items() if step['cache_hit']]
        keys = {k: v['cache_key'] for k, v in steps.items()}
        if label == 'cold':
            require(not hits, 'unexpected reuse on first run')
            check_sta(output, process)
        if label == 'warm':
            require(hits == STEPS and keys == previous, 'warm cache changed')
        if changed:
            require(changed not in hits and keys[changed] != previous[changed], f'stale {changed} receipt')
        previous.update(keys)
        gds = output / GDS
        recorded = read(output / 'steps/export_gds.receipt.json')['outputs'][str(gds)]
        require(gds.stat().st_size > 0 and digest(gds) == recorded['sha256'], 'unbound layout')
        elapsed = numeric(receipt['elapsed_seconds'], label)
        line = done.stdout.decode().splitlines()[0]
        require(line == f'RustEDA Flow [{banner}] design=counter '
                f'pdk={process["name"]} device=auto elapsed={elapsed:.2f}s', f'unexpected summary {line}')
        results[label] = dict(terminal=line, elapsed_seconds=elapsed, exit_code=done.returncode,
                              raw_sha256=digest(source), gds_sha256=recorded['sha256'],
                              cached=hits, coverage=receipt['manufacturability']['metrics'],
                              error=receipt['error']['code'] if negative else None,
                              slow_transition_violations=steps['sta']['evidence']['metrics']['ss']['metrics']
                              ['max_transition_violating'])
        if label == 'cold':
            results[label]['stages_s'] = {key: numeric(s['elapsed_seconds'], key) for key, s in steps.items()}
            results[label]['coverage_by_corner'] = {
                name: corner['metrics'] for name, corner in steps['sta']['evidence']['metrics'].items()
            }
        print(pdk, label, line, flush=True)

    run('cold')
    run('warm')
    run('skip-lec', '--skip', 'lec')
    run('recovered', changed='report_manufacturability')
    rtl.write_text(rtl.read_text().replace("count + 24'd1", "count + 24'd3"))
    run('rtl', changed='synth')
    shutil.copyfile(HERE / rtl.name, rtl)
    run('rtl-restored', changed='synth')
    sdc.write_text(sdc.read_text().replace('set_output_delay -clock design_clock 1 ',
                                           'set_output_delay -clock design_clock 1.1 '))
    run('constraint', changed='prepare_inputs')
    # A launcher isolates tool identity changes without modifying an installed executable.
    launcher = run_dir / ('rustsys' + ('.exe' if os.name == 'nt' else ''))
    source = run_dir / 'launcher.rs'
    source.write_text('''#![deny(unsafe_code)]
fn main() {
    let status = std::process::Command::new(env!("COUNTER_ENGINE"))
        .env("COUNTER_REPLAY", env!("COUNTER_VARIANT"))
        .args(std::env::args_os().skip(1))
        .status().expect("launch rustsys");
    std::process::exit(status.code().unwrap_or(1));
}
''')
    cfg = read(config)
    cfg['tools'] = {'rustsys': launcher.name}
    config.write_text(json.dumps(cfg))
    for version in ('a', 'b'):
        subprocess.run(['rustc', source, '-o', launcher], check=True, timeout=60, cwd=ROOT / 'apps',
                       env={**os.environ, 'COUNTER_VARIANT': version, 'COUNTER_ENGINE': tools['rustsys']['path']})
        run('launcher-' + version, changed='synth')
    return dict(tools={k: t['sha256'] for k, t in tools.items()}, runs=results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument('--fixtures', action='store_true')
    modes.add_argument('--live', action='store_true')
    parser.add_argument('--pdk', default='ihp,sky130')
    args = parser.parse_args()
    pdks = args.pdk.split(',')
    require(len(set(pdks)) == len(pdks) and set(pdks) <= EXPECTED['processes'].keys(), 'choose ihp,sky130')
    for pdk in pdks:
        verify_fixture(pdk)
        print(pdk, 'CLI and fixtures checked without a PDK')
    if args.fixtures:
        return
    work = ROOT / '.work'
    work.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix='first-chip-', dir=work))
    print('Local logs and receipts in', root.relative_to(ROOT), flush=True)
    head = git('rev-parse', 'HEAD')
    clean = not git('status', '--porcelain', '--ignore-submodules=none')
    host = platform.processor() or platform.machine()
    if sys.platform == 'darwin':
        host = subprocess.check_output(['sysctl', '-n', 'machdep.cpu.brand_string'], text=True).strip()
    record = dict(schema='rusteda.first-chip.v1', commit=head, date=datetime.now(timezone.utc).date().isoformat(),
                  host=host, os=platform.system(), inputs_sha256=digest(HERE / 'expected.json'),
                  runner_sha256=digest(Path(__file__)), results={})
    for pdk in pdks:
        record['results'][pdk] = exercise(pdk, root/pdk)
    record['clean'] = clean and head == git('rev-parse', 'HEAD') and not git(
        'status', '--porcelain', '--ignore-submodules=none')
    (root/'projection.json').write_text(json.dumps(record, indent=2, sort_keys=True) + '\n')


if __name__ == '__main__':
    try:
        main()
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f'first chip: {error}')
