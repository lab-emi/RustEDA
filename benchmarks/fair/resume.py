#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Continue a stopped sweep without replacing the outcome of any attempted job.

Run from the original clean checkout with the private sweep directory as
argument, after verifying the previous supervisor and its workers have exited.
The continuation script can live outside that checkout. Its digest is recorded.
"""
from datetime import datetime, timezone
from pathlib import Path
import argparse
import json
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path.cwd()/'benchmarks/fair'))
import run


def schedule(root):
    for i, period in enumerate(run.PLAN['periods_ns']):
        for j, key in enumerate(run.PLAN['design']):
            arms = run.PLAN['arms']
            k = (i+j) % len(arms)
            for arm in arms[k:] + arms[:k]:
                yield root/f'{key}-{period}', key, period, arm


def verify(result, jobs):
    run.require(not run.git('status', '--porcelain', '--ignore-submodules=none') and result['clean'] is True
                and run.git('rev-parse', 'HEAD') == result['commit'], 'use the original clean revision')
    files = [run.HERE/'protocol.json', run.HERE/'yosys', Path(run.__file__),
             run.ROOT/'scripts/bench_m6_same_host.py', run.ROOT/'examples/first-chip/expected.json']
    run.require({f.name: run.digest(f) for f in files} == result['hashes']
                and run.digest(run.HERE.parent/'loop/run.py') == result['timer_sha256']
                and run.inputs() == result['pdk'] and run.tools() == result['tools']
                and subprocess.check_output(['sysctl', '-n', 'machdep.cpu.brand_string'],
                                            text=True).strip() == result['host'], 'sweep environment changed')
    count = len(result['attempts'])
    run.require(count <= len(jobs), 'excess observations')
    for index, (parent, key, period, arm) in enumerate(jobs):
        if index % len(run.PLAN['arms']) == 0:
            with tempfile.TemporaryDirectory(dir=parent.parent) as temp:
                fresh = Path(temp)/parent.name
                run.require(run.configure(fresh, key, period) == result['native'], 'native tools changed')
                for name in ('design.sdc', 'native.json', 'librelane.json'):
                    expected = (fresh/name).read_text().replace(str(fresh), str(parent))
                    run.require((parent/name).read_text() == expected, f'changed {parent.name}/{name}')
        work = parent/arm
        if index < count:
            row = result['attempts'][index]
            run.require((row['design'], row['period_ns'], row['arm']) == (key, period, arm)
                        and row['sdc_sha256'] == run.digest(parent/'design.sdc')
                        and row['config_sha256'] == config_hash(parent, arm)
                        and all(row['cost'][s + '_sha256'] == run.digest(work/('outer.'+s))
                                for s in ('stdout', 'stderr')), 'checkpoint mismatch')
        elif index > count:
            run.require(not work.exists(), 'out of order job directories')


def config_hash(parent, arm):
    return run.digest(parent/('librelane.json' if arm == 'librelane' else 'native.json'))


def resume(root, reason):
    checkpoint = root/'checkpoint.json'
    run.require(root.parent == run.ROOT/'.work' and not (root/'projection.json').exists(),
                'expected an unfinished local sweep')
    original = run.read(checkpoint)
    jobs = list(schedule(root))
    verify(original, jobs)
    done = len(original['attempts'])
    run.require(0 < done < len(jobs), 'no remaining jobs')
    backup = root/f'checkpoint-{done}.json'
    if not backup.exists():
        with backup.open('xb') as f:
            f.write(checkpoint.read_bytes())
    run.require(backup.read_bytes() == checkpoint.read_bytes(), 'different checkpoint backup')
    original.setdefault('continuations', []).append({
        'completed_before_stop': done, 'checkpoint_sha256': run.digest(backup),
        'reason': reason, 'script_sha256': run.digest(Path(__file__)),
        'date_utc': datetime.now(timezone.utc).date().isoformat(),
    })
    for parent, key, period, arm in jobs[done:]:
        work = parent/arm
        print(key, period, arm, flush=True)
        if work.exists():
            # The interrupted process was never reaped. Inferring an exit code,
            # duration, resource usage or even a timeout would misstate the data.
            run.require(len(original['attempts']) == done and not (work/'summary.json').exists(),
                        'unexpected existing output or uncollected summary')
            cost = dict(exit_code=None, timed_out=None, wall_s=None, user_s=None,
                        system_s=None, peak_rss_bytes=None, stdout_sha256=run.digest(work/'outer.stdout'),
                        stderr_sha256=run.digest(work/'outer.stderr'))
            row = run.collect(work, key, arm, cost)
            row['status'] = 'interrupted'
            row['interrupted_files'] = {p.relative_to(work).as_posix(): run.digest(p)
                                        for p in sorted(work.rglob('*')) if p.is_file()}
        else:
            work.mkdir()
            cost = run.timed([sys.executable, Path(run.__file__).resolve(), arm], work,
                             'outer', run.PLAN['timeout_s'])
            try:
                row = run.collect(work, key, arm, cost)
            except Exception as exc:
                row = dict(arm=arm, cost=cost, status='projection error', error=type(exc).__name__, score=None)
        row.update(design=key, period_ns=period, sdc_sha256=run.digest(parent/'design.sdc'),
                   config_sha256=config_hash(parent, arm))
        original['attempts'].append(row)
        staged = root/'checkpoint.tmp'
        run.save(staged, original)
        staged.replace(checkpoint)
        print(row['status'], cost['wall_s'], flush=True)
    verify(original, jobs)
    run.save(root/'projection.json', original)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('sweep', type=Path)
    parser.add_argument('--reason', choices=['host-restart', 'supervisor-stopped'], required=True)
    args = parser.parse_args()
    resume(args.sweep.resolve(strict=True), args.reason)
