#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Render reviewed claim blocks from typed measurements. Use --check in CI."""
from __future__ import annotations

import argparse
import json
import re
import sys
from urllib.parse import urljoin, urlsplit

from audit_receipts import DESIGNS, read_inputs
from generate_diagrams import outputs as diagrams
from release_data import DOMAIN, ROOT, local, manifest, numeric, pointer, require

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

    return ('{% if page and page.file.src_uri == "index.md" %}\n' + script(app) +
            '\n{% elif page and page.file.src_uri == "faq.md" %}\n' +
            script(faq) + '\n{% endif %}\n')


def digest_text(config, files):
    routes = [
        ('Run a design', 'flows'), ('Technology data', 'pdks'),
        ('Coverage and limits', 'verification'), ('Mixed-signal simulation', 'mixed-signal'),
        ('What Changed in Our Numbers', 'errata'), ('Sources and independence', 'independence-and-sources'),
    ]
    lines = ['# RustEDA', '', '> ' + config['description'], '',
             'GF180MCU D is a preview. Confirm final candidates with independent reference tools.',
             'Reject missing, skipped or partial required checks. Keep unavailable metrics unknown.',
             '', '## Start here']
    lines.extend(f'- [{title}]({DOMAIN}{slug}/)' for title, slug in routes)
    lines.extend(['', '## Engines and foundation'])
    lines.extend(f"- [{m['name']}]({DOMAIN}modules/{m['name'].lower()}/) — {m['title']}"
                 for m in config['modules'])
    short = '\n'.join(lines) + '\n'
    full = [short]
    for title, slug in routes + [('FAQ', 'faq')]:
        path = ROOT / f'docs/{slug}.md'
        body = files.get(path, path.read_text())
        body = re.sub(r'^---\n.*?\n---\n', '', body, count=1, flags=re.S)
        body = re.sub(r'<!-- /?facts:[\w-]+ -->\n?', '', body)

        def absolute(match):
            href = match[1]
            if urlsplit(href).scheme:
                return match[0]
            if href.startswith('../'):
                parts = href[3:].split('/')
                if parts[0] == 'modules':
                    return f']({DOMAIN}modules/{parts[1].lower()}/)'
                path = 'independence-and-sources' if 'NOTICES' in href else 'benchmarks'
                return f']({DOMAIN}{path}/)'
            route = href.removesuffix('.md') + '/' if href.endswith('.md') else href
            return '](' + urljoin(DOMAIN, route) + ')'

        full.append(re.sub(r'\]\(([^ )]+)\)', absolute, body).strip())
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
    files = diagrams()
    locations = {
        'README.md': ['intro', 'terminal', 'matrix', 'summary'],
        'docs/index.md': ['intro', 'terminal'], 'docs/benchmarks.md': ['summary'],
        'docs/agents/rf.md': ['rf'], 'docs/first-chip.md': ['first', 'counter_limits'],
        'docs/benchmarks/multi-design.md': ['comparison'], 'docs/mixed-signal.md': ['bridge'],
        'docs/verification.md': ['rules'],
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
