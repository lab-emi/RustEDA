#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Record the live EMS campaign, preserving references and cached sections as separate evidence."""
from datetime import datetime, timezone
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
MOD = ROOT/'modules/RustEMS'
sys.path[:0] = [str(ROOT/'scripts'), str(ROOT/'benchmarks/loop')]
from release_data import digest, git, read, require
from score_candidate import canonical_hash
from run import timed


def tree(base):
    paths = {str(f.relative_to(base)):digest(f) for f in base.rglob('*') if f.is_file()}
    require(bool(paths), 'reference directory is empty')
    return canonical_hash(paths)


def main():
    require(not git('status','--porcelain','--ignore-submodules=none'), 'dirty checkout')
    sha, revision = git('rev-parse','HEAD'), git('rev-parse','HEAD',repo=MOD)
    binary = Path(os.environ.get('CARGO_TARGET_DIR',ROOT/'.work/target/RustEMS'))/'release/rustems'
    require(binary.is_absolute() and binary.is_file(), 'build the release CLI with Cargo')
    source = MOD/'benchmarks/run_m6_v02_campaign.py'
    stored = Path(os.environ['RUSTEMS_REFERENCE'])
    gates = Path(os.environ['RUSTEMS_GATES'])
    folder = Path(tempfile.mkdtemp(dir=ROOT/'.work',prefix='ems-'))
    print(folder,flush=True)
    raw = folder/'result.json'
    result = dict(schema='rusteda.ems-rerun.v1', commit=sha, module=revision, clean=True,
                  date=datetime.now(timezone.utc).date().isoformat(),
                  host=subprocess.check_output(['sysctl','-n','machdep.cpu.brand_string'],text=True).strip(),
                  compiler=subprocess.check_output(['rustc','--version'],cwd=MOD,text=True).strip(),
                  binary_sha256=digest(binary), referee_tree_sha256=tree(stored), gates_tree_sha256=tree(gates),
                  scripts={str(p.relative_to(ROOT)):digest(p) for p in (source,source.parent/'harness.py',
                           Path(__file__), ROOT/'benchmarks/loop/run.py')},
                  status='incomplete', raw_sha256=None)
    cost = timed([sys.executable,'-u',source,'--bin',binary,'--out',raw,'--referee',stored,'--gates',gates],
                 folder,'outer',2400)
    result['cost'] = cost
    if raw.is_file():
        doc = read(raw)
        result['raw_sha256'] = digest(raw)
        require(doc['binary']['source_commit'] == revision and doc['binary']['source_modified'] is False
                and doc['binary']['sha256'] == result['binary_sha256'], 'source or executable mismatch')
        result.update(campaign=doc['version'], executable=doc['binary']['version'], failures=doc['failures'],
                      sources=doc['sources'], omitted=doc['sections_not_run'], method=doc['method'])
        # Report all live rows, without duplicating cached application results.
        result['live'] = {k:doc[k] for k,v in doc['sources'].items() if v == 'live'}
        if not (cost['timed_out'] or cost['exit_code'] or doc['failures'] or doc['sections_not_run']):
            result['status'] = 'completed'
    require(git('rev-parse','HEAD') == sha and git('rev-parse','HEAD',repo=MOD) == revision
            and not git('status','--porcelain','--ignore-submodules=none') and digest(binary) == result['binary_sha256']
            and tree(stored) == result['referee_tree_sha256'] and tree(gates) == result['gates_tree_sha256'],
            'inputs changed during measurement')
    (folder/'projection.json').write_text(json.dumps(result, indent=2, allow_nan=False, sort_keys=True)+'\n')
    print(result['status'], flush=True)
    return int(result['status'] != 'completed')


if __name__ == '__main__':
    sys.exit(main())
