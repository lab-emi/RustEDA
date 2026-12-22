#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Record every outcome of the matched-input implementation sweep, including incomplete tools."""
from __future__ import annotations

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(ROOT/'scripts'), str(HERE.parent/'loop')]
import bench_m6_same_host as stages
from release_data import digest, git, read, require
from score_candidate import EXPECTED, canonical_hash
from importlib.util import module_from_spec, spec_from_file_location

timer = spec_from_file_location('counter_timer', HERE.parent/'loop/run.py')
counter_timer = module_from_spec(timer)
timer.loader.exec_module(counter_timer)
timed = counter_timer.timed

PLAN = read(HERE/'protocol.json')
BIN = ROOT/'.work/target/RustEDA/release/rusteda'


def save(path, record):
    path.write_text(json.dumps(record, sort_keys=True, indent=2, allow_nan=False) + '\n')


def tools():
    names = 'openroad sta klayout yosys yosys-abc netgen magic verilator'.split()
    ids = {n: digest(Path(shutil.which(n))) for n in names}
    ids.update({n: digest(Path(os.environ[n])) for n in ['LL_DRIVER', 'LL_PYTHON']})
    ids['pyosys'] = digest(next((Path(os.environ['PYOSYS_DIR'])/'pyosys').glob('libyosys*.so')))
    return ids


def freeze(path, base):
    require(re.fullmatch(r'[a-zA-Z0-9_./+-]+', str(path)), 'use simple, Tcl-safe paths')
    require(path.is_file() and path.resolve().is_relative_to(base.resolve()), 'missing or misplaced input')
    return digest(path)


def pdk(config):
    return Path(os.environ['IHP_ROOT' if config['pdk'] == 'ihp-sg13g2' else 'SKY_ROOT'])


def inputs():
    work = Path(os.environ['RUSTEDA_WORK'])
    for c in PLAN['design'].values():
        require(c['threads'] == PLAN['threads'] and all(c[k] is True for k in ('resize','lint','lec','close_antenna')),
                'unmatched controls')
        for path, sha in c['rtl_files'].items():
            require(freeze(work/path, work) == sha, f'RTL changed at {path}')
    processes = {}
    for platform, spec in EXPECTED['processes'].items():
        base = pdk({'pdk': spec['name']})
        for path, sha in spec['inputs'].items():
            require(freeze(base/path, base) == sha, f'PDK changed at {path}')
        extra = {str(f.relative_to(base)): digest(f)
                 for d in ['librelane','klayout/tech','netgen','magic'] for f in (base/'libs.tech'/d).rglob('*')
                 if f.is_file() and f.suffix in {'.drc','.lvs','.json','.rb','.py','.tcl','.rules','.magicrc','.info'}}
        processes[platform] = dict(commit=spec['commit'], pdk_sha256=canonical_hash(spec['inputs']),
                                   verification_tree_sha256=canonical_hash(extra))
    return processes


def mirror(src, dst):
    """Adapt only the external IHP configuration names in a private view. Keep the PDK read-only."""
    dst.mkdir(parents=True)
    for f in src.iterdir():
        if f.name in ['libs.tech', 'librelane', 'sg13g2_stdcell'] and f.is_dir():
            mirror(f, dst/f.name)
        elif f.name == 'config.tcl' and f.parent.name in ['librelane', 'sg13g2_stdcell']:
            text = f.read_text()
            for a, b in [('CELL_LIBS','LIB'), ('1p20V','1p50V'), ('1p08V','1p35V'), ('1p32V','1p65V')]:
                text = text.replace(a, b)
            (dst/f.name).write_text(text)
        else:
            (dst/f.name).symlink_to(f)


def configure(folder, key, period):
    folder.mkdir()
    c = dict(PLAN['design'][key])
    rtl = [str(Path(os.environ['RUSTEDA_WORK'])/p) for p in c['rtl_files']]
    sdc = folder/'design.sdc'
    sdc.write_text(f"""create_clock -name design_clock -period {period} [get_ports {{{c['clock_port']}}}]
set_input_delay -clock design_clock {period/10:g} [all_inputs]
set_output_delay -clock design_clock {period/10:g} [all_outputs]
set_max_fanout 16 [current_design]
set_max_transition 1.0 [current_design]
set_max_capacitance 0.1 [current_design]
""")
    c.update(rtl_files=rtl, sdc=str(sdc), pdk_root=str(pdk(c)), clock_period_ns=period)
    save(folder/'native.json', c)
    threads = PLAN['threads']
    ll = dict(DESIGN_NAME=c['top_module'], VERILOG_FILES=rtl, CLOCK_PORT=c['clock_port'], CLOCK_PERIOD=period,
              PNR_SDC_FILE=str(sdc), SIGNOFF_SDC_FILE=str(sdc), FP_SIZING='absolute',
              DIE_AREA=c['die_area'], CORE_AREA=c['core_area'], DRT_THREADS=threads, STA_THREADS=threads,
              KLAYOUT_DRC_THREADS=threads, KLAYOUT_XOR_THREADS=threads, RUN_POST_GRT_DESIGN_REPAIR=True,
              DESIGN_REPAIR_MAX_SLEW_PCT=20, DESIGN_REPAIR_MAX_CAP_PCT=20, GRT_DESIGN_REPAIR_MAX_SLEW_PCT=10,
              GRT_DESIGN_REPAIR_MAX_CAP_PCT=10, RUN_ANTENNA_REPAIR=True, GRT_ANTENNA_REPAIR_ITERS=5,
              DRT_ANTENNA_REPAIR_ITERS=5, GRT_ANTENNA_REPAIR_MARGIN=10, DRT_ANTENNA_REPAIR_MARGIN=10)
    save(folder/'librelane.json', ll)
    dry = json.loads(subprocess.check_output([BIN, 'flow','run','--config',folder/'native.json',
                      '--verify','native','--device','cpu','--dry-run'], cwd=ROOT, timeout=60))
    require(dry['pdk'] == c['pdk'] and dry['threads'] == threads
            and [s['id'] for s in dry['steps'] if s['selected']] == EXPECTED['steps'], 'unexpected plan')
    return {k: v['sha256'] for k, v in dry['tools'].items()}


def worker(arm):
    file = Path.cwd().parent/'native.json'
    c = read(file)
    key, threads, base = c['design_name'], c['threads'], pdk(c)
    env = os.environ.copy()
    if arm == 'librelane':
        ihp = c['pdk'] == 'ihp-sg13g2'
        mount = Path.cwd().parents[1]/'pdk' if ihp else base.parent
        env.update(YOSYS_REAL=shutil.which('yosys'), PATH=str(HERE)+os.pathsep+env['PATH'])
        os.execve(env['LL_DRIVER'], [env['LL_DRIVER'], '--manual-pdk', '--pdk-root', str(mount),
                  '--pdk', c['pdk'], '--scl', 'sg13g2_stdcell' if ihp else 'sky130_fd_sc_hd',
                  '--run-tag','sweep','--jobs',str(threads),str(file.with_name('librelane.json'))], env)
    elif arm == 'native':
        result = stages.run_rusteda_design(key, file, BIN, Path.cwd(), threads, base, env, modes=('cpu',))
    elif arm == 'openroad':
        result = stages.run_oss_design(key, file, Path(shutil.which('openroad')), Path.cwd(), threads, base, env)
    else:
        raise ValueError(arm)
    save(Path('summary.json'), result)


def collect(folder, key, arm, cost):
    row = dict(arm=arm, cost=cost, status='timeout' if cost['timed_out'] else 'failed',
               raw_sha256=None, gds_sha256=None, sdc_matches=None, score=None)
    summary = folder/'summary.json'
    outputs = folder/('oss_native' if arm == 'openroad' else 'rusteda_cpu')/key
    if summary.exists():
        r = read(summary)
        row.update(raw_sha256=digest(summary), status='reported', wire_um=r['routed_wirelength_um'],
                   vias=r['routed_vias'], timing=r['opensta'])
        if arm == 'openroad':
            row.update(checks=r['signoff'], lint_exit=r['lint_rc'], area_um2=r['design_area_um2'],
                       route_report_bytes=r['drt_drc_bytes'], stages_s=r['stages_s'])
        else:
            row.update(checks=r['external_signoff'], area_um2=r['non_filler_area_um2'])
    if arm == 'native':
        receipt = outputs/'flow-receipt.json'
        if receipt.is_file():
            r = read(receipt, 64 << 20)
            row.update(receipt_sha256=digest(receipt), ok=r['ok'], coverage=(r.get('manufacturability') or {}).get('metrics'),
                       errors=[s['step'] for s in r['steps'] if s['status'] not in ['completed','cached']
                               or (s.get('evidence') or {}).get('verdict') != 'passed'])
            if r['ok'] is not True:
                row['status'] = 'timeout' if cost['timed_out'] else 'failed'
        sdc = outputs/'artifacts/prepare_inputs/design.sdc'
        gds = outputs/'artifacts/export_gds/design.gds'
    elif arm == 'openroad':
        sdc = outputs/'design.sdc'
        gds = outputs/(PLAN['design'][key]['top_module']+'.gds')
        row['post_route_repair'] = (outputs/'pre_repair.drc').is_file() and (outputs/'06_routed.odb').is_file()
    else:
        run = folder.parent/'runs/sweep'
        logs = [run/'error.log', folder/'outer.stderr', folder/'outer.stdout']
        text = '\n'.join(p.read_text(errors='replace') for p in logs if p.is_file())
        stages_done = sorted(d.name for d in run.glob('[0-9]*-*') if d.is_dir())
        row.update(last_stage=stages_done[-1] if stages_done else None,
                   corner_api_error='define_corners' in text and 'invalid command name' in text,
                   raw_sha256=digest(logs[0]) if logs[0].is_file() else cost['stdout_sha256'])
        if cost['exit_code'] == 0:
            row['status'] = 'reported'
        return row
    if sdc.is_file():
        row['sdc_matches'] = digest(sdc) == digest(folder.parent/'design.sdc')
    if gds.is_file():
        row['gds_sha256'] = digest(gds)
    return row


def main():
    require(not git('status','--porcelain','--ignore-submodules=none'), 'clean recursive checkout required')
    require(sys.platform == 'darwin' and PLAN['attempts'] == 1, 'requires macOS and the fixed protocol')
    root = Path(tempfile.mkdtemp(dir=ROOT/'.work', prefix='sweep-'))
    print(root, flush=True)
    require(re.fullmatch(r'[a-zA-Z0-9_./+-]+', str(root)), 'use a simple checkout path')
    mirror(Path(os.environ['IHP_ROOT']), root/'pdk/ihp-sg13g2')
    result = dict(schema='rusteda.clock-sweep.v1', commit=git('rev-parse','HEAD'), clean=True,
                  date=datetime.now(timezone.utc).date().isoformat(),
                  host=subprocess.check_output(['sysctl','-n','machdep.cpu.brand_string'],text=True).strip(),
                  pdk=inputs(), tools=tools(), hashes={f.name:digest(f) for f in [
                      HERE/'protocol.json', HERE/'yosys', Path(__file__), ROOT/'scripts/bench_m6_same_host.py',
                      ROOT/'examples/first-chip/expected.json']},
                  timer_sha256=digest(HERE.parent/'loop/run.py'), attempts=[])
    jobs = []
    for i, period in enumerate(PLAN['periods_ns']):
        for j, key in enumerate(PLAN['design']):
            parent = root/f'{key}-{period}'
            ids = configure(parent, key, period)
            require(result.setdefault('native', ids) == ids, 'native tools changed')
            arms = PLAN['arms']
            k = (i+j) % len(arms)
            for arm in arms[k:]+arms[:k]:
                jobs.append((parent, key, period, arm))
    for parent, key, period, arm in jobs:
        folder = parent/arm
        folder.mkdir()
        print(key, period, arm, flush=True)
        cost = timed([sys.executable, Path(__file__).resolve(), arm], folder, 'outer', PLAN['timeout_s'])
        try:
            row = collect(folder, key, arm, cost)
        except Exception as exc:
            row = dict(arm=arm, cost=cost, status='projection error', error=type(exc).__name__, score=None)
        row.update(design=key, period_ns=period, sdc_sha256=digest(parent/'design.sdc'),
                   config_sha256=digest(parent/('librelane.json' if arm=='librelane' else 'native.json')))
        result['attempts'].append(row)
        save(root/'checkpoint.json',result)
        print(row['status'], round(cost['wall_s'],2),flush=True)
    require(not git('status','--porcelain','--ignore-submodules=none') and git('rev-parse','HEAD') == result['commit']
            and inputs() == result['pdk'] and tools() == result['tools'], 'checkout or inputs changed during sweep')
    save(root/'projection.json', result)


if __name__ == '__main__':
    if len(sys.argv) == 1:
        main()
    else:
        worker(sys.argv[1])
