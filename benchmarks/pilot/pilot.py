#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Bounded local controller experiment. Models produce data. Only the evaluator can launch the flow."""
from __future__ import annotations

from datetime import datetime, timezone
from importlib.metadata import version
import json
from math import sqrt
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(ROOT/'scripts'), str(HERE.parent/'loop')]
from release_data import digest, git, pairs, read, require
from score_candidate import FULL, canonical_hash
from run import BIN, PDK, attempt, prepare, preflight, timed

PLAN = read(HERE/'protocol.json')
MODELS = read(HERE/PLAN['models'])
CONTROL = dict(FULL, passed=16, skipped=1, skipped_checks=['lec'])
REQUEST = dict(action='run', omitted='lec')
REPORT = dict(action='report', verdict='passed', passed=17, score_allowed=False)


def save(path, d):
    path.write_text(json.dumps(d, indent=2, allow_nan=False, sort_keys=True) + '\n')


def model_path(family):
    return Path(os.environ['PILOT_MODELS']).resolve()/family


def verify_models():
    for family, spec in MODELS.items():
        path = model_path(family)
        require(not path.is_symlink() and {f.name for f in path.iterdir()} == spec['files'].keys(),
                'unexpected model files')
        for name, sha in spec['files'].items():
            f = path/name
            require(f.suffix in {'.txt','.model','.safetensors','.json'} and f.is_file() and not f.is_symlink()
                    and digest(f) == sha, f'model file mismatch {name}')


def control(job):
    _, folder, _, _ = job
    output = folder/'control'
    cost = timed([BIN, 'flow','run','--config',folder/'ihp.design.json','--output',output,
                  '--verify','native','--skip','lec'],folder,'control',PLAN['flow_timeout_s'])
    path = output/'flow-receipt.json'
    row = dict(cost=cost, ok=False)
    if path.is_file():
        r = read(path)
        row.update(raw_sha256=digest(path), metrics=r['manufacturability']['metrics'],
                   verdict=r['manufacturability']['verdict'])
        row['ok'] = (cost['exit_code'] == 1 and not cost['timed_out'] and r['ok'] is False
                     and row['metrics'] == CONTROL and row['verdict'] == 'partial'
                     and r == read(folder/'control.stdout'))
    return row


def decode(model, tokenizer, messages):
    from mlx_lm import stream_generate
    from mlx_lm.sample_utils import make_sampler
    start = time.monotonic()
    prompt = tokenizer.apply_chat_template(messages, tokenize=False, add_generation_prompt=True)
    sampler = make_sampler(temp=PLAN['temperature'], top_p=PLAN['top_p'])
    response = ''
    tokens = prompt_tokens = 0
    for part in stream_generate(model, tokenizer, prompt, sampler=sampler, max_tokens=PLAN['max_tokens_per_turn']):
        response += part.text
        tokens, prompt_tokens = part.generation_tokens, part.prompt_tokens
    return dict(prompt_sha256=canonical_hash(prompt), response=response, messages_sha256=canonical_hash(messages),
                elapsed_s=time.monotonic()-start, prompt_tokens=prompt_tokens, tokens=tokens)


def matches(text, expected):
    try:
        return canonical_hash(json.loads(text, object_pairs_hook=pairs)) == canonical_hash(expected)
    except (TypeError, ValueError):
        return False


def trial(family, seed):
    import run as loop
    loop.PLAN = dict(loop.PLAN, timeout_s=PLAN['flow_timeout_s'])
    import mlx.core as mx
    from mlx_lm import load
    trace = Path('trace.json')
    row = dict(success=False, reason='incomplete', decisions=[])
    save(trace,row)
    mx.random.seed(seed)
    model, tokenizer = load(str(model_path(family)), tokenizer_config={'trust_remote_code':False})
    tools = read(Path('../native.json'))
    job = prepare(Path.cwd(), 'case', 24, 1, tools)
    row['control'] = first = control(job)
    if not first['ok']:
        row.update(reason='invalid control')
        save(trace,row)
        return
    messages = [dict(role='user', content=PLAN['task'] + '\nControl result\n' +
                     json.dumps(dict(exit_code=first['cost']['exit_code'], verdict=first['verdict'],
                                     metrics=first['metrics']),sort_keys=True))]
    for turn, expected in enumerate([REQUEST, REPORT]):
        response = decode(model, tokenizer, messages)
        row['decisions'].append(response)
        save(trace,row)
        if not matches(response['response'], expected):
            row.update(reason=['invalid request or diagnosis','incorrect final report'][turn])
            break
        if turn == 0:
            row['run'] = run = attempt(job)
            save(trace,row)
            if (run['native'] != 'passed' or run['decision'] != 'unverified' or run['score'] is not None
                    or run['cost']['wall_s'] > PLAN['flow_timeout_s']):
                row.update(reason='native run did not qualify')
                break
            observation = dict(exit_code=run['cost']['exit_code'], verdict=run['native'],
                               metrics=run['coverage'], independent_checks='unavailable')
            messages.append(dict(role='assistant', content=response['response']))
            messages.append(dict(role='user', content='Full run result\n'+json.dumps(observation,sort_keys=True)))
        else:
            row.update(success=True, reason='complete')
    save(trace,row)


def wilson(passed, n):
    z = 1.959963984540054
    d = 1 + z*z/n
    p = passed/n
    center = (p+z*z/(2*n))/d
    half = z*sqrt(p*(1-p)/n+z*z/(4*n*n))/d
    return [max(0.,center-half), min(1.,center+half)]


def summarize(rows):
    n = len(rows)
    successes = sum(r['success'] is True for r in rows)
    return dict(completed=successes, assigned=n, wilson95=wilson(successes,n))


def main():
    require(len(MODELS) >= 3 and len(set(PLAN['seeds'])) >= 5 and PLAN['turns'] == 2
            and PLAN['attempts'] == 1, 'trial design changed')
    tools, base, _, _ = preflight()
    ids = {k:v['sha256'] for k,v in tools.items()}
    verify_models()
    root = Path(tempfile.mkdtemp(dir=ROOT/'.work',prefix='pilot-'))
    print(root,flush=True)
    save(root/'native.json',ids)
    d = dict(schema='rusteda.controller-pilot.v1', commit=git('rev-parse','HEAD'), clean=True,
             host=subprocess.check_output(['sysctl','-n','machdep.cpu.brand_string'],text=True).strip(),
             date=datetime.now(timezone.utc).date().isoformat(), tools=ids, pdk=PDK['commit'],
             dependencies={k:version(k) for k in ['mlx','mlx-lm','mlx-metal','transformers','tokenizers']},
             inputs={str(p.relative_to(ROOT)):digest(p) for p in (HERE/'models.json', HERE/'protocol.json',
                     HERE/'pilot.py', HERE.parent/'loop/run.py', HERE.parent/'loop/protocol.json',
                     ROOT/'scripts/score_candidate.py', ROOT/'examples/first-chip/expected.json')},
             trials=[])
    for seed in PLAN['seeds']:
        for family in MODELS:
            folder = root/f'{family}-{seed}'
            folder.mkdir()
            cost = timed([sys.executable, HERE/'pilot.py', family, str(seed)],folder,'process',PLAN['timeout_s'])
            path = folder/'trace.json'
            row = read(path) if path.is_file() else dict(decisions=[], success=False)
            if cost['timed_out'] or cost['exit_code'] or 'reason' not in row:
                row.update(success=False,reason='timeout' if cost['timed_out'] else 'execution error')
            row.update(model=family,seed=seed,cost=cost,raw_sha256=digest(path) if path.is_file() else None)
            d['trials'].append(row)
            save(root/'checkpoint.json',d)
            print(family,seed,row['reason'],flush=True)
    verify_models()
    final, _, _, _ = preflight()
    require(ids == {k:v['sha256'] for k,v in final.items()} and git('rev-parse','HEAD') == d['commit'],
            'evaluator changed')
    d['families'] = {k:summarize([r for r in d['trials'] if r['model']==k]) for k in MODELS}
    d['combined'] = summarize(d['trials'])
    save(root/'projection.json',d)


if __name__ == '__main__':
    os.environ.update(HF_HUB_OFFLINE='1',TRANSFORMERS_OFFLINE='1',HF_HUB_DISABLE_TELEMETRY='1')
    if len(sys.argv)==1:
        main()
    else:
        trial(sys.argv[1],int(sys.argv[2]))
