#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Fail closed on incomplete evidence, unknown publication inputs and incorrect attribution."""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib

from release_data import ROOT, SITE, digest, git, local, manifest, read, require

IDENTITY = 'Chang Gao <gaochangw@outlook.com>'
FORBIDDEN = re.compile('claude|anthropic|co-authored-by', re.I)
LOCKED_DOCS = ('.', 'modules/RustRCX', 'modules/RustSRAM', 'modules/RustSTA', 'modules/RustSys')


def fingerprints(records, root=ROOT):
    for name, sha in records.items():
        path = local(name, root)
        require(path.is_file() and digest(path) == sha, f'missing or modified: {root.name}/{name}')


def dependency_pins(repo, common):
    for file in ('Cargo.toml', 'Cargo.lock'):
        path = repo / file
        if not path.exists():
            continue
        text = path.read_text()
        if repo.name != 'RustEDA-Common':
            pins = re.findall(r'RustEDA-Common(?:\.git)?(?:\?rev=|[^\n]+?\brev\s*=\s*")([0-9a-f]{40})', text)
            require(pins and set(pins) == {common}, f'{repo.name} {file} common revision')
        if file.endswith('toml'):
            authors = tomllib.loads(text).get('workspace', {}).get('package', {}).get('authors', [])
            require(not FORBIDDEN.search(str(authors)), f'{repo.name} authors')


def check_docs_lock(path):
    lines = path.read_text().replace('\\\n', ' ').splitlines()
    packages = [line.strip() for line in lines if line.strip() and not line.strip().startswith('#')]
    require(any(line.startswith('mkdocs-material==9.8.3 ') for line in packages), f'{path} Material pin')
    for line in packages:
        require(re.fullmatch(r'[\w.-]+==[\w.+-]+(?:\s+--hash=sha256:[a-f0-9]{64})+', line),
                f'{path} unpinned dependency: {line[:48]}')


def source_credits():
    doc = manifest('sources')
    fingerprints(doc['bibliographies'])
    occurrences = 0
    expected = {}
    for filename in doc['bibliographies']:
        for kind, key, body in re.findall(r'(?ms)^@(\w+)\{([^,]+),(.*?)^\}', local(filename).read_text()):
            occurrence = dict(re.findall(r'(?m)^ *(\w+)\s*=\s*\{(.*?)\},?\s*$', body))
            entry = doc['entries'][key]
            require(entry['fields'] == occurrence and entry['kind'] == kind and 'title' in occurrence,
                    f'bibliography conflict: {key}')
            expected.setdefault(key, []).append(filename)
            occurrences += 1
    require(len(expected) == 42 and occurrences == 81 and
            {k: v['origins'] for k, v in doc['entries'].items()} == expected, 'bibliography coverage')
    roles = {source['role'] for source in doc['credits']}
    require(roles == {'redistributed', 'consulted', 'background', 'black-box reference', 'not measured'},
            'credit roles')
    reading = doc['further_reading']
    require(len({r['url'] for r in reading}) == len(reading) and all(
        r['role'] == 'background' and r['url'].startswith('https://') and r['title'].strip()
        for r in reading), 'invalid background reading')
    require({r['module'] for r in reading} == {m['name'] for m in manifest('claims')['modules']}
            - {'RustSys', 'RustEDA-Common'}, 'missing reading for an engine')


def rule_inventory():
    repo = ROOT / 'modules/RustDRC'
    with (repo / 'third-party/deck-rules.csv').open() as stream:
        rules = list(csv.DictReader(stream))
    decks = {p.name: read(p)['rules'] for p in (repo / 'fixtures/pdk').glob('*-deck.json')}
    seen = set()
    for entry in rules:
        key = entry['deck'], int(entry['index'])
        require(key not in seen and entry['project_license'] and entry['reference_repository'], 'rule attribution')
        seen.add(key)
        rule = decks[key[0]][key[1]]
        body = json.dumps(rule, ensure_ascii=False, sort_keys=True, separators=(',', ':')).encode()
        require(hashlib.sha256(body).hexdigest() == entry['rule_sha256']
                and rule['id'] == entry['local_id'], f'rule drift: {key}')
    require(len(decks) == 4 and len(seen) == sum(map(len, decks.values())) == 1016, 'deck coverage')
    layout = ROOT / 'modules/RustLayout/crates/rustlayout-tech/decks'
    for name in decks:
        if 'maximal' not in name:
            require(digest(layout / name) == digest(repo / 'fixtures/pdk' / name), f'{name} mirror')


def check_notices(repo, entries):
    require({'LICENSE', 'LICENSES/Apache-2.0.txt', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'REUSE.toml'} <= entries.keys(),
            f'{repo.name} incomplete project notices')
    if repo == ROOT:
        require({'LICENSES/SHL-0.51.txt', 'third-party/picorv32/LICENSE', 'third-party/MPL-2.0/LICENSE'} <= entries.keys(),
                'missing hardware or dependency license')
        require('docs/site-notices.txt' in entries, 'website notices missing')
        files = manifest('publication')['files']
        for src, dest in [('docs/site-notices.txt', 'site-notices.txt'), ('NOTICE', 'notice.txt'),
                          ('LICENSE', 'license.txt')]:
            require(any(f['source'] == src and f['destination'] == dest and f['sha256'] == entries[src]
                        and f['kind'] == 'download' for f in files), f'website notices not delivered: {src}')
    elif f'modules/{repo.name}' in LOCKED_DOCS:
        require(entries.get('docs/_tools/site-notices.txt') == digest(ROOT/'docs/site-notices.txt'),
                f'{repo.name} website notices missing or stale')
        def export_check(module):
            owner = module.name if module.name in ('RustSTA', 'RustSys') else 'RustEDA'
            header = f'# SPDX-FileCopyrightText: 2026 {owner} contributors'
            text = (module/'docs/_tools/package_material.py').read_text()
            require(text.splitlines()[2] == header, f'{module.name} export checker attribution')
            return text.replace(header, '', 1)
        require(export_check(repo) == export_check(ROOT/'modules/RustSTA'),
                f'{repo.name} standalone export checks differ')
    if repo.name in ('RustROAD', 'RustLayout', 'RustSchem'):
        require({'LICENSES/Ubuntu-font-1.0.txt', 'LICENSES/OFL-1.1.txt', 'LICENSES/MIT.txt',
                 'LICENSES/LicenseRef-Hack.txt', 'third-party/epaint_default_fonts/SHA256SUMS',
                 'third-party/epaint_default_fonts/FONT-SHA256SUMS'} <= entries.keys(), 'font coverage')
    if repo.name == 'RustSys':
        require('LICENSES/ISC.txt' in entries and 'REUSE.toml' in entries, 'SERV licensing')
    if repo.name == 'apps':
        require('third-party/MPL-2.0/LICENSE' in entries and 'option-ext' in
                (repo / 'THIRD_PARTY_NOTICES.md').read_text(), 'Studio source access')
        require(entries['third-party/MPL-2.0/LICENSE'] == digest(ROOT / 'third-party/MPL-2.0/LICENSE'),
                'different Studio and suite MPL terms')
    fingerprints(entries, repo)
    for name in ('CITATION.cff', 'RELEASE.md'):
        path = repo / name
        if path.exists():
            require(not FORBIDDEN.search(path.read_text()), f'prohibited field in {name}')
    for link in re.findall(r'\]\(([^)]+)\)', (repo / 'THIRD_PARTY_NOTICES.md').read_text()):
        if '://' not in link:
            require((repo / link.split('#')[0]).exists(), f'{repo.name} missing attribution link {link}')


def inventory():
    from collect_notices import check_supplements

    rights = manifest('rights')
    policy = rights['trademarks']
    require(policy['use'] == 'descriptive' and policy['authorization_claimed'] is False
            and policy['review_before_promotion'] is True, 'trademark posture')
    require(rights['channels']['binary'] == rights['channels']['packages'] == 'hold' and rights['holds'],
            'distribution requires a separate channel review')
    pins = {}
    for entry in git('ls-files', '-s', '--', 'modules/').splitlines():
        mode, sha, stage, name = entry.split()
        require(mode == '160000' and stage == '0', f'not a clean gitlink: {name}')
        pins[name] = sha
    require(len(pins) == 13 and pins.keys() == {'modules/' + m['name'] for m in manifest('claims')['modules']},
            'submodule inventory')
    require(rights['notices'].keys() == {'.', 'apps', *pins}, 'incomplete notice inventory')
    for name, sha in pins.items():
        repo = local(name)
        require(git('rev-parse', 'HEAD', repo=repo) == sha, f'{name} does not match the gitlink')
    for name, entries in rights['notices'].items():
        repo = ROOT if name == '.' else local(name)
        check_notices(repo, entries)
        if name != '.':
            dependency_pins(repo, pins['modules/RustEDA-Common'])
        if name != 'apps':
            require('AGENTS.md' in (repo / '.gitignore').read_text().splitlines()
                    and not git('ls-files', '--', 'AGENTS.md', repo=repo), f'{name} private instructions')
    files = git('ls-files', '--recurse-submodules').splitlines()
    locks = {name for name in files if Path(name).name == 'Cargo.lock'}
    require(locks == rights['locks'].keys() and len(locks) == 15, 'lockfile inventory')
    fingerprints(rights['locks'])
    supplements = check_supplements(rights)
    for name in locks:
        packages = tomllib.loads(local(name).read_text())['package']
        for package in packages:
            if package['name'] == 'serde_json':
                require(tuple(map(int, package['version'].split('.'))) >= (1, 0, 157), f'{name} serde_json')
    for name in files:
        if Path(name).name == 'Cargo.toml':
            authors = tomllib.loads(local(name).read_text()).get('package', {}).get('authors', [])
            require(not FORBIDDEN.search(str(authors)), f'author metadata: {name}')
    for folder in LOCKED_DOCS:
        check_docs_lock(ROOT / folder / 'docs/requirements.txt')
    for name in ('RustSpice', 'RustLVS', 'RustEMS', 'RustSim', 'RustROAD'):
        repo = ROOT / 'modules' / name
        with (repo / 'third-party' / ('pdk-fixtures.csv' if name == 'RustROAD' else 'inputs.csv')).open() as stream:
            for row in csv.DictReader(stream):
                fingerprints({row['file']: row['sha256']}, repo)
                if 'generator' in row:
                    fingerprints({row['generator']: row['generator_sha256']}, repo)
    rcx = ROOT / 'modules/RustRCX'
    require(digest(ROOT / 'modules/RustLayout/crates/rustlayout-edit/tests/fixtures/L_b.gds') ==
            digest(ROOT / 'modules/RustEMS/examples/ihp_28ghz_lna_rsi/evolved/L_b.gds'),
            'layout editor fixture differs from the RustEMS input register')
    require(digest(rcx/'benchmarks/results.json') == digest(rcx/'docs/benchmarks/results.json'), 'RCX mirror')
    with (rcx / 'third-party/profiles.csv').open() as stream:
        for row in csv.DictReader(stream):
            for folder in (rcx, ROOT / 'modules/RustROAD'):
                fingerprints({'fixtures/pdk/' + row['profile']: row['profile_sha256']}, folder)
            fingerprints({row['rustroad_builder']: row['inspected_builder_sha256']}, ROOT / 'modules/RustROAD')
    source_credits()
    rule_inventory()
    return dict(repositories=14, locks=len(locks), binary_distribution='hold', references=42,
                supplements=len(supplements), notice_reviews=sum('review' in r for r in supplements.values()))


def validate_commit(sha, meta, raw, repo=ROOT):
    require(not FORBIDDEN.search(meta), f'{sha} prohibited metadata')
    author, committer, message = meta.split('\n', 2)
    require(author == committer == IDENTITY, f'{sha} unexpected author or committer')
    trailers = subprocess.check_output(['git', 'interpret-trailers', '--parse'], cwd=repo,
                                      input=message + '\n', text=True, timeout=10).splitlines()
    require(trailers == raw == ['Signed-off-by: ' + IDENTITY] and
            len(re.findall(r'(?im)^\s*Signed-off-by\s*:', message)) == 1, f'{sha} invalid DCO')


def commits(base, head, repo=ROOT):
    def revision(ref):
        return git('rev-parse', '--verify', '--end-of-options', ref + '^{commit}', repo=repo)
    start, stop = revision(base), revision(head)
    require(git('merge-base', start, stop, repo=repo) == start and start != stop, 'empty or divergent range')
    revisions = git('rev-list', f'{start}..{stop}', repo=repo).splitlines()
    for sha in revisions:
        meta = git('show', '-s', '--format=%an <%ae>%n%cn <%ce>%n%B', sha, repo=repo)
        raw = git('show', '-s', '--format=%(trailers)', sha, repo=repo).splitlines()
        validate_commit(sha, meta, raw, repo)
    return dict(commits=len(revisions))


def archives():
    script = ROOT / 'modules/RustSys/verification/benchmarks/open-hardware/audit_serv.py'
    result = json.loads(subprocess.check_output([sys.executable, '-I', str(script)], timeout=90))
    require(result == dict(regular_sets=52, hard_link_sets=32, regular_files=936, hard_links=576),
            'archive counts')
    return result


def site():
    from build_docs import prepare, reviewed
    from publish_facts import publish
    from release_site import audit_site
    publish(True)
    publication = manifest('publication')
    reviewed(publication)
    result = audit_site(SITE, publication)
    # Rebuild in isolation to detect a changed output even when links and markup remain valid.
    with tempfile.TemporaryDirectory(dir=ROOT / '.work') as tmp:
        stage, out = Path(tmp) / 'source', Path(tmp) / 'site'
        stage.mkdir()
        prepare(publication, stage, out)
        for page in SITE.rglob('*.html'):
            other = out / page.relative_to(SITE)
            require(digest(page) == digest(other), f'page changed after build: {page.name}')
        require(digest(SITE/'search/search_index.json') == digest(out/'search/search_index.json'),
                'search index changed after build')
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    for command, flag in [('inventory', '--recursive'), ('site', '--all-targets'),
                          ('archives', '--verify-members'), ('receipts', '--check'), ('claims', '--check')]:
        sub.add_parser(command).add_argument(flag, action='store_true', required=True)
    history = sub.add_parser('commits')
    history.add_argument('--base', required=True)
    history.add_argument('--head', required=True)
    chip = sub.add_parser('first-chip')
    group = chip.add_mutually_exclusive_group(required=True)
    group.add_argument('--fixtures', action='store_true')
    group.add_argument('--live', action='store_true')
    chip.add_argument('--pdk', default='ihp,sky130')
    args = parser.parse_args()
    if args.command == 'receipts':
        import audit_receipts
        result = audit_receipts.check()
    elif args.command == 'claims':
        from publish_facts import publish
        result = dict(derived_files=publish(True))
    elif args.command == 'commits':
        result = commits(args.base, args.head)
    elif args.command == 'first-chip':
        runner = ROOT / 'examples/first-chip/check.py'
        require(runner.is_file(), 'first-chip runner unavailable')
        subprocess.run([sys.executable, str(runner), '--live' if args.live else '--fixtures',
                        '--pdk', args.pdk], cwd=ROOT, timeout=1800, check=True)
        result = dict(mode='live' if args.live else 'fixtures')
    else:
        result = {'inventory': inventory, 'site': site, 'archives': archives}[args.command]()
    print(json.dumps({'check': args.command, **result}, sort_keys=True))


if __name__ == '__main__':
    try:
        main()
    except (OSError, KeyError, TypeError, IndexError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f'release audit: {error}')
