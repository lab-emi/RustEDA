#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Render reviewed claim blocks from typed measurements. Use --check in CI."""
from __future__ import annotations

import argparse
import json
import re
import sys
from urllib.parse import unquote, urljoin, urlsplit

from sweep_evidence import render as render_sweep
from audit_receipts import DESIGNS, read_inputs
from generate_diagrams import outputs as diagrams
from release_data import DOMAIN, ROOT, git, local, manifest, numeric, pointer, require

LABELS = ('IHP SHA-256', 'IHP PicoRV32', 'IHP AES', 'SKY130A SHA-256')
COSTS = ('area', 'wire', 'vias')


def resolve(data, spec):
    doc = data[spec['source']]
    op, ref, denominator = (spec[k] for k in ('formula', 'pointer', 'denominator'))
    require(spec['exclude'] == [], 'exclusions need a separate cohort')
    if op in ('series', 'mib_to_gib', 'delta_percent'):
        result = []
        for name in DESIGNS:
            value = numeric(pointer(doc, ref.replace('*', name)), ref)
            if op == 'delta_percent':
                require(denominator == ref.replace('/rusteda/', '/oss_native_m6/'), 'wrong reference')
                base = numeric(pointer(doc, denominator.replace('*', name)), denominator)
                require(base > 0, 'nonpositive reference')
                value = 100 * (value / base - 1)
            elif op == 'mib_to_gib':
                require(denominator == 1024, 'invalid memory conversion')
                value /= denominator
            else:
                require(denominator is None, 'unexpected divisor')
            result.append(value)
        return result
    require(denominator is None, 'unregistered denominator')
    value = pointer(doc, ref)
    require(value is not None, f'unknown value {ref}')
    if op == 'value':
        return value
    if op == 'decrease':
        other = spec['subtrahend']
        require(other == ref.replace('/baseline/', '/evolved/'), 'wrong comparison endpoint')
        return numeric(value, ref) - numeric(pointer(doc, other), other)
    if op == 'native_count':
        return sum(r['native'] == 'passed' for r in value)
    if op == 'strict_count':
        return sum(row['rusteda']['flow_ok'] is True for row in value.values())
    if op == 'count':
        return len(value)
    if op == 'partial_corners':
        return sum(r['metrics']['drv_status'] == 'partial' for v in value for r in v['corners'].values())
    if op == 'diagnostic':
        require('LEC004' in value, 'missing failure')
        return 'LEC004'
    if op in ('min_raw_iou', 'fixtures', 'backends'):
        fixtures = {v['fixture'] for v in value}
        devices = {v['device'] for v in value}
        require(devices == {'gpu', 'cpu'} and len(value) == len(fixtures) * len(devices)
                == len({(v['fixture'], v['device']) for v in value})
                and all(v['interior_diff_gt1px'] == 0 for v in value), 'invalid render sample')
        return {'min_raw_iou': min(v['raw_iou'] for v in value),
                'fixtures': len(fixtures), 'backends': len(devices)}[op]
    raise ValueError(f'unknown formula {op}')


def render_blocks(config, data):
    metrics = config['metrics']
    values = {k: resolve(data, v) for k, v in metrics.items()}
    for key in COSTS:
        require(metrics[key]['formula'] == 'delta_percent', 'costs must be differences')
    for key, quantity in zip(COSTS, ('non_filler_area_um2', 'routed_wirelength_um', 'routed_vias')):
        require(metrics[key]['source'] == 'dec22' and
                metrics[key]['pointer'] == '/designs/*/rusteda/' + quantity, f'wrong metric for {key}')
    for key, field in [('sram1', 'single-port'), ('sram2', 'two-port')]:
        for attr in ('total', 'better', 'unmeasured'):
            spec = metrics[f'{key}_{attr}']
            require(spec['source'] == key and spec['pointer'] == '/' + attr,
                    f'incorrect {field} sample or denominator')

    def display(key, surface, row=None, digits=None):
        require(surface in metrics[key]['surfaces'], f'unapproved placement of {key}')
        v = values[key]
        places = metrics[key]['decimal_places'] if digits is None else digits

        def fmt(x):
            if isinstance(x, str):
                return x.removeprefix('rustems ') if key == 'ems_binary' else x
            if key in COSTS:
                return f'{x:+.{places}f}%'.replace('-', '−')
            return f'{x:,.{places}f}'

        if not isinstance(v, list):
            return fmt(v)
        if row is not None:
            return fmt(v[row])
        return f'{fmt(min(v))} to {fmt(max(v))}'

    result = {}
    required = {'RustROAD': set(COSTS), 'RustSRAM': {f'sram{i}_{field}' for i in [1, 2]
                for field in ('total', 'better', 'unmeasured')},
                'RustLayout': {'fixtures', 'backends', 'iou', 'pairs'},
                'RustEMS': {'ems_binary', 'ems_version', 'ems_date'},
                'RustLVS': {'lvs_old', 'lvs_recheck'},
                'RustDRC': {'standard', 'maximal', 'matched', 'audited', 'sky', 'gf'}}
    required.update(matrix={'standard', 'maximal', 'gf', 'sky'},
                    terminal={'ihp_time', 'counter_date', 'counter_host'},
                    rf={'baseline_rej_22ghz_db', 'evolved_rej_22ghz_db', 'rejection_loss',
                        'baseline_rej_34ghz_db', 'evolved_rej_34ghz_db'})
    require(required.keys() <= config['templates'].keys(), 'missing result or coverage block')
    for name in ('bridge', 'RustSim'):
        required[name] = {'idle', 'active', 'events', 'stress_ms'}
    for key, text in config['templates'].items():
        fields = re.findall(r'\{(\w+)\}', text)
        require(required.get(key, set()).issubset(fields), f'missing disclosure in {key}')
        result[key] = text.format(**{k: display(k, key) for k in fields})
    cold = data['counter']['results']['ihp']['runs']['cold']
    require(cold['terminal'] in result['terminal'].splitlines(), 'changed terminal output')
    result['intro'] = f"# {config['headline']}\n\n**{config['thesis']}**"
    d = {k: display(k, 'summary') for k in ('period', 'strict', 'submitted', 'partial', *COSTS)}
    table = [
        f"On an Apple M6 at a {d['period']} ns constraint, {d['strict']} of {d['submitted']} designs "
        "passed the historical flow policy. PicoRV32 failed strict equivalence (`LEC004`). "
        "Electrical coverage was partial. Our OpenROAD-based recipe omitted post-route antenna "
        "repair, clock-net repair and slew and capacitance margins.",
        '',
        '| Metric | RustEDA | Our OpenROAD-based recipe |',
        '| --- | --- | --- |',
        f"| RTL through layout checks | {display('native','summary',digits=2)} s | "
        f"{display('reference','summary',digits=0)} s |",
        f"| Peak memory | {display('memory','summary')} GiB | {display('ref_memory','summary')} GiB |",
    ]
    for key, label in zip(COSTS, ('Cell area', 'Wire length', 'Vias')):
        losses = sum(x > 0 for x in values[key])
        table.append(f"| {label} | {d[key]} | Lower on {losses} of {d['submitted']} |")
    table.extend(['', 'Ranges include the failed run. [Full results and limits]'
                  f'({DOMAIN}benchmarks/multi-design/).'])
    result['summary'] = '\n'.join(table)
    lines = [
        '| Design | RustEDA (s) | Our OpenROAD-based recipe (s) | Cell area | Wire length | Vias | Historical flow result |',
        '| --- | ---: | ---: | ---: | ---: | ---: | --- |',
    ]
    for i, (name, label) in enumerate(zip(DESIGNS, LABELS, strict=True)):
        row = data['dec22']['designs'][name]['rusteda']
        outcome = 'Passed' if row['flow_ok'] else 'Failed, `LEC004`'
        cells = [display(k, 'comparison', i) for k in ('native', 'reference', *COSTS)]
        lines.append('| ' + ' | '.join([label, *cells, outcome]) + ' |')
    result['comparison'] = '\n'.join(lines)
    rows = values['measured_grid']
    require(rows == data['loop']['attempts'] and 'grid' in metrics['measured_grid']['surfaces'],
            'unexpected counter population')
    def grid(k):
        return display(k, 'grid')
    table = [f"{grid('loop_date')} · {grid('loop_host')} · IHP SG13G2.",
             f"{grid('successful')} of {grid('all_attempts')} designs passed native checks in "
             f"{grid('elapsed')} s of wall time. The table shows increment by column and width by row.",
             '']
    cells = {}
    for row in rows:
        label = row['label']
        key = (int(label[1:3]), int(label[-2:]))
        require(key not in cells and row['score'] is None, 'duplicate or promoted counter')
        outcome = 'Pass' if row['native'] == 'passed' else 'Reject'
        if label in data['loop']['external']:
            outcome += ' †'
        cells[key] = outcome
    widths = sorted({w for w, i in cells})
    increments = sorted({i for w, i in cells})
    table.extend(['| Bits | ' + ' | '.join(f'+{i}' for i in increments) + ' |',
                  '| ---: |' + ' --- |' * len(increments)])
    for width in widths:
        table.append(f'| {width} | ' + ' | '.join(cells[width, i] for i in increments) + ' |')
    table.extend(['', f"† KLayout found no geometry or antenna markers in the {grid('sampled')} layouts "
                  'selected before the run. Independent timing and connectivity checks are missing. '
                  'Every candidate remains unverified and unscored.'])
    result['grid'] = '\n'.join(table)
    cohort = values['pilot_combined']
    def completion(row):
        return f"{row['completed']}/{row['assigned']}"
    def interval(row):
        return '–'.join(f'{100*v:.1f}%' for v in row['wilson95'])
    require(all('pilot' in metrics['pilot_'+k]['surfaces'] for k in ('combined','trials','families')),
            'pilot placement')
    pilot = [f"**Strict completion was {completion(cohort)}** across all assigned trials. "
             f"The descriptive 95% Wilson interval was {interval(cohort)}.",
             '', '| Local model | Completed | 95% Wilson interval |', '| --- | ---: | ---: |']
    for name,row in values['pilot_families'].items():
        pilot.append(f'| {name} | {completion(row)} | {interval(row)} |')
    from collections import Counter
    causes = Counter(r['reason'] for r in values['pilot_trials'])
    pilot.extend(['', f"{causes['invalid request or diagnosis']} attempts failed at the first response. "
                  f"{causes['incorrect final report']} more failed at the final decision. "
                  "All assigned trials are included."])
    result['pilot'] = '\n'.join(pilot)
    def evidence(key, surface):
        require(surface in metrics[key]['surfaces'], f'unapproved placement of {key}')
        return values[key]

    sweep = evidence('sweep_attempts', 'clock_sweep')
    require(sweep == data['clock_sweep']['attempts'], 'incomplete sweep')
    result['clock_sweep'] = render_sweep(sweep, dict(zip(DESIGNS, LABELS, strict=True)))
    decks = evidence('process_suites', 'profiles')
    suites = ('main', 'antenna', 'density', 'latchup')
    rows = ['| Native deck | Main | Antenna | Density | Latch-up |',
            '| --- | ---: | ---: | ---: | ---: |']
    for label, slug, key in [
            ('IHP standard', 'ihp-sg13g2', 'standard'), ('IHP maximal', 'ihp-sg13g2-maximal', 'maximal'),
            ('SKY130A', 'sky130A', 'sky'), ('GF180MCU D', 'gf180mcuD', 'gf')]:
        counts = decks[f'{slug}-drc-deck.json']
        require(set(counts) == set(suites) and sum(counts.values()) == values[key], 'suite count')
        rows.append(f'| {label} | ' + ' | '.join(str(counts[k]) for k in suites) + ' |')
    result['suites'] = '\n'.join(rows)
    rows = ['| Profile | Threads | Rules | Markers | Exit | Wall (s) | Peak RSS (GiB) |',
            '| --- | ---: | ---: | ---: | ---: | ---: | ---: |']
    for profile in ('standard', 'maximal'):
        for r in evidence('replay_' + profile, 'profiles'):
            rows.append(f"| {profile} | {r['flags'][-1]} | {r['rules_evaluated']} | {r['total_violations']} "
                        f"| {r['exit_code']} | {r['wall_s']:.2f} | {r['peak_rss_bytes']/1024**3:.2f} |")
    result['profiles'] = '\n'.join(rows)
    full = ['| Profile | Suite | Cases | No markers | With markers | Unverified | Exact matches |',
            '| --- | --- | ---: | ---: | ---: | ---: | ---: |']
    for profile in ('standard', 'maximal'):
        replay = evidence('p21_' + profile, 'full_replay')
        require(replay == data['p21_' + profile]['rows'], 'incomplete replay table')
        for suite in sorted({r['suite'] for r in replay}):
            cases = [r for r in replay if r['suite'] == suite]
            clean = sum(r['status'] == 'clean' for r in cases)
            errors = sum(r['status'] == 'violations' for r in cases)
            same = sum(all(r['matched'].values()) for r in cases)
            full.append(f'| {profile} | {suite} | {len(cases)} | {clean} | {errors} | '
                        f'{len(cases)-clean-errors} | {same} |')
    result['full_replay'] = '\n'.join(full)
    def rerun(k):
        return evidence('rerun_' + k, 'ems_replay')
    live = rerun('live')
    sweep = live['afs_201pt_aaa']
    missed = sum(not r['under_budget'] for r in sweep.values())
    rows = [f"On {rerun('date')} the {rerun('host')} completed {len(live)} live sections of "
            f"campaign {rerun('campaign')} with `{rerun('executable')}` at revision "
            f"`{rerun('module')[:12]}`. **{missed} of {len(sweep)} adaptive sweeps missed their budgets.**",
            '', '| Sweep | Wall (s) | Budget (s) | Result |', '| --- | ---: | ---: | --- |']
    for name, r in sweep.items():
        outcome = 'Within budget' if r['under_budget'] else 'Over budget'
        rows.append(f"| `{name}` | {r['rustems_wall_s']:.3f} | {r['budget_s']:.1f} | {outcome} |")
    result['ems_replay'] = '\n'.join(rows)
    credits = ['| Project or author | Role | Scope |', '| --- | --- | --- |']
    for row in manifest('sources')['credits']:
        credits.append(f"| {row['name']} | {row['role']} | {row['scope']} |")
    result['credits'] = '\n'.join(credits)
    reading = ['| Tool | Background reading |', '| --- | --- |']
    for r in manifest('sources')['further_reading']:
        reading.append(f"| {r['module']} | [{r['title']}]({r['url']}) |")
    result['reading'] = '\n'.join(reading)
    notices = ['| Repository | Notices | License texts |', '| --- | --- | --- |']
    for name in ['RustEDA'] + [m['name'] for m in config['modules']]:
        base = '..' if name == 'RustEDA' else '../modules/' + name
        notices.append(f'| {name} | [Project]({base}/NOTICE) · [Third parties]({base}/THIRD_PARTY_NOTICES.md) '
                       f'| [License directory]({base}/LICENSES) |')
    result['notice_links'] = '\n'.join(notices)
    return result


def metadata(config):
    app = {'@context': 'https://schema.org', '@type': 'SoftwareApplication',
           'name': 'RustEDA', 'url': DOMAIN, 'description': config['description'],
           'applicationCategory': 'DeveloperApplication',
           'license': 'https://www.apache.org/licenses/LICENSE-2.0'}
    qa = config['faq']
    faq = {'@context': 'https://schema.org', '@type': 'FAQPage',
           'mainEntity': [{'@type': 'Question', 'name': qa['question'],
                           'acceptedAnswer': {'@type': 'Answer', 'text': qa['answer']}}]}

    def script(obj):
        body = json.dumps(obj, indent=2, ensure_ascii=False).replace('<', '\\u003c')
        return f'<script type="application/ld+json">\n{body}\n</script>'

    return ('{% if page and page.url == "" %}\n' + script(app) +
            '\n{% elif page and page.url == "faq/" %}\n' +
            script(faq) + '\n{% endif %}\n')


def digest_text(config, files):
    from build_docs import heading_fragment, repository_url
    modules = [ROOT / 'modules' / m['name'] for m in config['modules']]
    # Pages publishes only from main. Do not feed the suite commit back into its own digest.
    revisions = {repo: git('rev-parse', 'HEAD', repo=repo) for repo in modules}
    revisions[ROOT] = 'main'
    destinations = {ROOT / f['source']: f.get('url', f['destination']).removesuffix('index.html')
                    for f in manifest('publication')['files']}
    routes = [
        ('Your first chip', 'first-chip'), ('Install process data', 'pdks'),
        ('Coverage and limits', 'verification'), ('Use with other tools', 'interoperate'), ('FAQ', 'faq'),
        ('The loop and chip RSI', 'agents/index'), ('Agent quick start', 'agents/quickstart'),
        ('Schemas and examples', 'agents/contracts'), ('Concurrent edits', 'agents/concurrency'),
        ('Scoring', 'agents/scoring'), ('Negative controls', 'agents/controls'),
        ('RF co-design', 'agents/rf'), ('Controller pilot', 'agents/pilot'),
        ('Digital flow', 'flows'), ('Diagnosis', 'diagnose'), ('Layout checks', 'check-layout'),
        ('Analog and RF', 'analog'), ('Mixed-signal simulation', 'mixed-signal'),
        ('Memory macros', 'sram'), ('PCB RF', 'pcb-rf'), ('Test methods', 'how-we-test'),
        ('Receipts', 'receipts'), ('Comparisons', 'comparisons'), ('Corrections', 'errata'),
        ('Sources and independence', 'independence-and-sources'), ('Lineage', 'lineage'),
        ('Licenses', 'licenses'), ('Reporting', 'security'), ('Citation', 'cite'),
    ]
    lines = ['# RustEDA', '', '> ' + config['description'], '',
             'GF180MCU D is a preview. Confirm final candidates with independent reference tools.',
             'Reject missing, skipped or partial required checks. Keep unavailable metrics unknown.',
             '', '## Start here']
    for title, slug in routes:
        page = ROOT / f'docs/{slug}.md'
        lines.append(f'- [{title}]({DOMAIN}{destinations[page]})')
    lines.extend(['', '## Engines and foundation'])
    lines.extend(f"- [{m['name']}]({DOMAIN}modules/{m['name'].lower()}/) — {m['title']}"
                 for m in config['modules'])
    short = '\n'.join(lines) + '\n'
    full = [short]
    for title, slug in routes:
        path = ROOT / f'docs/{slug}.md'
        body = files.get(path, path.read_text())
        body = re.sub(r'^---\n.*?\n---\n', '', body, count=1, flags=re.S)
        body = re.sub(r'<!-- /?facts:[\w-]+ -->\n?', '', body)

        def absolute(match):
            url = urlsplit(match[1])
            if url.scheme:
                return match[0]
            target = (path.parent / unquote(url.path)).resolve() if url.path else path
            if target in destinations:
                anchor = heading_fragment(target, url.fragment, site=True)
                href = urlsplit(urljoin(DOMAIN, destinations[target]))._replace(fragment=anchor)
            else:
                href = urlsplit(repository_url(target, revisions, url.fragment))
            return '](' + href._replace(query=url.query).geturl() + ')'

        parts = re.split(r'(```.*?```|~~~.*?~~~)', body, flags=re.S)
        for i in range(0, len(parts), 2):
            parts[i] = re.sub(r'\]\(([^\s)]+)\)', absolute, parts[i])
        full.append(''.join(parts).strip())
    return short, '\n\n---\n\n'.join(full) + '\n'


def marked(text, name, content):
    start, end = f'<!-- facts:{name} -->', f'<!-- /facts:{name} -->'
    require(text.count(start) == text.count(end) == 1 and text.index(start) < text.index(end),
            f'missing or repeated block {name}')
    return text.split(start)[0] + start + '\n' + content + '\n' + end + text.split(end)[1]


def outputs():
    config = manifest('claims')
    data = read_inputs()
    blocks = render_blocks(config, data)
    from contract_schemas import outputs as contract_files
    files = {**diagrams(), **contract_files()}
    records = []
    for key, entry in sorted(manifest('sources')['entries'].items()):
        fields = ',\n'.join(f'  {k} = {{{v}}}' for k, v in entry['fields'].items())
        records.append(f"@{entry['kind']}{{{key},\n{fields}\n}}")
    files[ROOT / 'docs/references.bib'] = '\n\n'.join(records) + '\n'
    locations = {
        'README.md': ['intro', 'terminal', 'rsi', 'matrix', 'summary'],
        'docs/index.md': ['intro', 'terminal', 'rsi', 'durations', 'grid', 'counter_limits', 'rules', 'summary'],
        'docs/receipts.md': ['grid'], 'docs/agents/pilot.md': ['pilot'], 'docs/benchmarks.md': ['summary'],
        'docs/agents/rf.md': ['rf'], 'docs/first-chip.md': ['first', 'counter_limits'],
        'docs/benchmarks/multi-design.md': ['comparison'], 'docs/mixed-signal.md': ['bridge'],
        'docs/verification.md': ['rules', 'suites', 'profiles', 'full_replay'],
        'docs/how-we-test.md': ['ems_replay'], 'docs/comparisons.md': ['clock_sweep'],
        'docs/acknowledgements.md': ['credits'], 'docs/licenses.md': ['notice_links'],
        'docs/lineage.md': ['reading'],
    }
    for m in config['modules']:
        name = m['name']
        if name == 'RustEDA-Common':
            continue
        for path in ('README.md', 'docs/index.md'):
            locations[f'modules/{name}/{path}'] = [name]
    for source, keys in locations.items():
        path = local(source)
        content = path.read_text()
        for key in keys:
            content = marked(content, key, blocks[key])
        files[path] = content
    files[ROOT / 'docs/overrides/generated-data.html'] = metadata(config)
    short, full = digest_text(config, files)
    files[ROOT / 'docs/llms.txt'] = short
    files[ROOT / 'docs/llms-full.txt'] = full
    return files


def publish(check):
    stale = []
    files = outputs()
    for path, text in files.items():
        if path.is_file() and path.read_bytes() == text.encode():
            continue
        require(not path.is_symlink(), 'unsafe generated path')
        stale.append(str(path.relative_to(ROOT)))
        if not check:
            path.write_bytes(text.encode())
    require(not check or not stale, 'stale derived content: ' + ', '.join(stale))
    return len(files)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    try:
        print('Derived files:', publish(parser.parse_args().check))
    except (OSError, KeyError, ValueError, TypeError, IndexError) as error:
        sys.exit(f'publication: {error}')
