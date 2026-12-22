#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Run the preregistered throughput experiment on macOS with release binaries and installed IHP data."""
from __future__ import annotations

import concurrent.futures
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
from release_data import digest, git, read, require
from score_candidate import EXPECTED, canonical_hash, evaluate

PLAN = read(HERE / 'protocol.json')
EXAMPLE = ROOT / 'examples/first-chip'
BIN = ROOT / '.work/target/RustEDA/release/rusteda'
SOURCE = EXAMPLE / 'counter.sv'
PDK = EXPECTED['processes']['ihp']


def cases():
    return {f'w{bits:02}-i{inc:02}': (bits, inc) for bits in PLAN['widths'] for inc in PLAN['increments']}


def sample():
    def order(label):
        return hashlib.sha256(f"{PLAN['sampling_seed']}:{label}".encode()).digest()
    return sorted(cases(), key=order)[:PLAN['sample_size']]


def preflight():
    require(not git('status', '--porcelain', '--ignore-submodules=none'), 'use a clean recursive checkout')
    require(sys.platform == 'darwin' and BIN.is_file(), 'requires BSD time and the built CLI on macOS')
    require(len(cases()) == 24 and PLAN['attempts'] == 1, 'unexpected candidate protocol')
    for name, sha in EXPECTED['files'].items():
        require(digest(EXAMPLE/name) == sha, f'changed example {name}')
    plan = json.loads(subprocess.check_output([BIN, 'flow', 'run', '--config', ROOT/PLAN['input'],
                                               '--verify', 'native', '--dry-run'], timeout=60))
    require(plan['pdk'] == PDK['name'] and plan['scl'] == PDK['library']
            and [s['id'] for s in plan['steps'] if s['selected']] == EXPECTED['steps']
            and plan['threads'] == PLAN['threads_per_flow'], 'wrong native plan')
    base = Path(plan['pdk_assets']['root'])
    require(all(digest(base / path) == sha for path, sha in PDK['inputs'].items()), 'IHP revision mismatch')
    tool = shutil.which('klayout')
    require(tool is not None, 'install KLayout before this experiment')
    decks = base / 'libs.tech/klayout/tech/drc'
    return plan['tools'], base, Path(tool).resolve(), decks


def timed(argv, folder, tag, budget):
    stdout, stderr = folder/(tag+'.stdout'), folder/(tag+'.stderr')
    start = time.monotonic()
    with stdout.open('wb') as out, stderr.open('wb') as err:
        proc = subprocess.Popen(['/usr/bin/time', '-lp', *argv], cwd=folder, stdout=out, stderr=err,
                                start_new_session=True)
        timeout = False
        try:
            proc.wait(timeout=budget)
        except subprocess.TimeoutExpired:
            timeout = True
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
    seconds = time.monotonic() - start
    text = stderr.read_text(errors='replace')

    def metric(pattern):
        found = re.findall(pattern, text, flags=re.M)
        return float(found[-1]) if found else None

    return dict(exit_code=proc.returncode, timed_out=timeout, wall_s=seconds,
                user_s=metric(r'^user\s+([0-9.]+)'), system_s=metric(r'^sys\s+([0-9.]+)'),
                peak_rss_bytes=metric(r'^\s*(\d+)\s+maximum resident set size'),
                stdout_sha256=digest(stdout), stderr_sha256=digest(stderr))


def prepare(root, label, bits, increment, tools):
    folder = root/label
    folder.mkdir()
    rtl = SOURCE.read_text().replace('[23:0]', f'[{bits-1}:0]').replace('count[23]', f'count[{bits-1}]')
    rtl = rtl.replace("24'd0", f"{bits}'d0").replace("24'd1", f"{bits}'d{increment}")
    (folder/'counter.sv').write_text(rtl)
    for name in ('counter.sdc', 'ihp.design.json'):
        shutil.copyfile(EXAMPLE/name, folder/name)
    inputs = {str(folder / n): digest(folder/n) for n in ('counter.sv', 'counter.sdc', 'ihp.design.json')}
    policy = dict(inputs={Path(k).name: v for k, v in inputs.items()}, pdk='ihp', disabled=bits,
                  tools=tools, pdk_inputs=PDK['inputs'], protocol=digest(HERE/'protocol.json'))
    return label, folder, inputs, policy


def attempt(job):
    label, folder, inputs, policy = job
    output = folder/'output'
    bound = canonical_hash(policy)
    row = dict(label=label, inputs=policy['inputs'], policy_sha256=bound, native='not completed',
               reason='no receipt', score=None, decision='ineligible', gds_sha256=None, raw_sha256=None)
    try:
        row['cost'] = timed([BIN, 'flow', 'run', '--config', folder/'ihp.design.json', '--output',
                             output, '--verify', 'native'], folder, 'run', PLAN['timeout_s'])
        if row['cost']['timed_out']:
            row.update(native='timeout', reason='time budget')
            return row
        receipt_path = output / 'flow-receipt.json'
        if not receipt_path.is_file():
            row.update(reason='no native flow receipt')
            return row
        receipt = read(receipt_path)
        row['raw_sha256'] = digest(receipt_path)
        require(receipt == read(folder/'run.stdout'), 'inconsistent native output')
        code = row['cost']['exit_code']
        require(receipt['ok'] is (code == 0), 'exit and receipt disagree')
        gds = output / 'artifacts/export_gds/design.gds'
        if gds.is_file():
            row['gds_sha256'] = digest(gds)
        row['coverage'] = receipt['manufacturability']['metrics']
        failed = [s['step'] for s in receipt['steps'] if s['status'] != 'completed'
                  and s['step'] != 'report_manufacturability']
        require(all(name in EXPECTED['steps'] for name in failed), 'unknown stage')
        decision = evaluate(output, code, inputs=inputs, policy_hash=bound, observed_policy=policy,
                            pdk='ihp', disabled=policy['disabled'])
        if code:
            row.update(native='rejected', reason=', '.join(failed) or 'incomplete checks')
        elif decision['status'] == 'unverified':
            row.update(native='passed', reason='native checks passed', decision='unverified')
        else:
            row.update(native='excluded', reason='evidence or timing coverage')
            (folder/'diagnostic.txt').write_text(decision['reason'])
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as error:
        row.update(native='invalid', reason=type(error).__name__)
        (folder/'diagnostic.txt').write_text(str(error))
    return row


def external(root, row, binary, decks):
    label = row['label']
    if not row['gds_sha256']:
        return dict(status='unverified', reason='no layout')
    folder = root/'external'/label
    folder.mkdir(parents=True)
    layout = folder/'counter.gds'
    shutil.copyfile(root/label/'output/artifacts/export_gds/design.gds', layout)
    layout.chmod(0o444)
    require(digest(layout) == row['gds_sha256'], 'external input changed')
    records = {}
    for filename in PLAN['external']:
        deck = decks/filename
        tag = deck.stem
        report = folder/(tag+'.lyrdb')
        entry = timed([binary, '-zz', '-r', deck, '-rd', f'input={layout}', '-rd', 'topcell=counter',
                       '-rd', f'report={report}', '-rd', f'log={folder/(tag+".log")}', '-rd', 'threads=2'],
                      folder, tag, PLAN['external_timeout_s'])
        entry.update(deck_sha256=digest(deck), markers=None, report_sha256=None)
        if report.is_file():
            entry['report_sha256'] = digest(report)
            try:
                xml = ET.parse(report).getroot()
                if (entry['exit_code'] == 0 and not entry['timed_out'] and xml.tag == 'report-database'
                        and xml.find('categories/category') is not None and xml.find('items') is not None):
                    entry['markers'] = len(xml.findall('./items/item'))
            except ET.ParseError:
                pass
        records[filename] = entry
    counts = [v['markers'] for v in records.values()]
    status = 'unverified' if None in counts else 'markers' if any(counts) else 'clear on sampled decks'
    return dict(status=status, gds_sha256=digest(layout), checks=records)


def main():
    tools, base, binary, decks = preflight()
    head = git('rev-parse', 'HEAD')
    root = Path(tempfile.mkdtemp(dir=ROOT/'.work', prefix='loop-'))
    print('Local evidence', root.relative_to(ROOT), flush=True)
    identities = {name: item['sha256'] for name, item in tools.items()}
    tasks = [prepare(root, label, *parameters, identities) for label, parameters in cases().items()]
    flags = {str(f.relative_to(decks)): digest(f) for f in decks.rglob('*') if f.is_file()
             and f.suffix in {'.drc', '.json', '.rb', '.py'} and not {'testing','docs'} & set(f.parts)}
    result = dict(schema='rusteda.counter-throughput.v1', commit=head, date=datetime.now(timezone.utc).date().isoformat(),
                  host=subprocess.check_output(['sysctl', '-n', 'machdep.cpu.brand_string'], text=True).strip(),
                  protocol_sha256=digest(HERE/'protocol.json'), runner_sha256=digest(Path(__file__)),
                  evaluator_sha256=digest(ROOT/'scripts/score_candidate.py'), pdk=PDK['commit'],
                  tool_sha256=identities, reference_sha256=digest(binary), deck_tree_sha256=canonical_hash(flags),
                  selected=sample(), attempts=[], external={})
    start = time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(PLAN['workers']) as pool:
        for row in pool.map(attempt, tasks):
            result['attempts'].append(row)
            print(row['label'], row['native'], row['reason'], flush=True)
    result['elapsed_s'] = time.monotonic() - start
    index = {x['label']: x for x in result['attempts']}
    for label in result['selected']:
        result['external'][label] = external(root, index[label], binary, decks)
        print('KLayout', label, result['external'][label]['status'], flush=True)
    current, base2, tool2, _ = preflight()
    result['clean'] = (head == git('rev-parse', 'HEAD') and tools == current and base == base2
                       and result['reference_sha256'] == digest(tool2)
                       and all(digest(decks/p) == sha for p, sha in flags.items()))
    (root/'projection.json').write_text(json.dumps(result, indent=2, sort_keys=True) + '\n')
    require(result['clean'], 'changed evidence')
    print('Batch seconds', round(result['elapsed_s'], 3))


if __name__ == '__main__':
    main()
