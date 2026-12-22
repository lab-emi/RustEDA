#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Build a local notice review directory for a target, without compiling or publishing."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import tomllib

from release_data import ROOT, digest, git, local, manifest, read, require

REGISTRY = 'registry+https://github.com/rust-lang/crates.io-index'
TERMS = re.compile(r'(LICEN[CS]E|COPYING|NOTICE|COPYRIGHT|AUTHORS)(?:[._-][\w.-]+)?', re.I)
SUPPLEMENTS = 'third-party/cargo/supplements.json'


def check_supplements(rights):
    entries = rights['notices']['.']
    require(SUPPLEMENTS in entries and digest(local(SUPPLEMENTS)) == entries[SUPPLEMENTS],
            'missing dependency notice register')
    locks = {}
    for filename in rights['locks']:
        for item in tomllib.loads(local(filename).read_text())['package']:
            if item.get('source') == REGISTRY:
                key = item['name'] + '-' + item['version']
                require(locks.setdefault(key, item['checksum']) == item['checksum'], 'crate checksum conflict')
    records = read(local(SUPPLEMENTS))
    for key, record in records.items():
        require(key in locks and record['archive_sha256'] == locks[key] and record['basis']
                and record['license'] and record['texts'], f'invalid supplement {key}')
        for file in record['texts']:
            require(file in entries and digest(local(file)) == entries[file], f'missing terms for {key}')
        if 'font_notices' in record:
            require((local(record['font_notices']) / 'FONT-SHA256SUMS').is_file(), 'font notices missing')
    return records


def targets():
    yield 'rusteda', 'apps', 'rusteda-cli', ['--no-default-features']
    yield 'rusteda-studio', 'apps', 'rusteda-cli', []
    yield 'rusteda-ams', 'apps', 'rusteda-ams', []
    for module in manifest('claims')['modules']:
        name = module['name']
        if name != 'RustEDA-Common':
            yield name.lower(), 'modules/' + name, name.lower() + '-cli', []


def graph(workspace, package, target, flags, registry):
    project = local(workspace)
    args = ['cargo', 'tree', '--locked', '--offline', '--target', target, '-p', package,
            '--edges', 'normal', '--prefix', 'none', '--format', '{p}|{f}', '--charset', 'ascii', *flags]
    report = subprocess.check_output(args, cwd=project, text=True, timeout=120)
    lock = tomllib.loads((project / 'Cargo.lock').read_text())
    packages = {}
    for row in report.splitlines():
        ident, sep, enabled = row.partition('|')
        m = re.fullmatch(r'(\S+) v(\S+)( .*)?', ident)
        require(sep and m, 'unexpected cargo tree row')
        name, version = m[1], m[2]
        key = name + '-' + version
        matches = [p for p in lock['package'] if p['name'] == name and p['version'] == version]
        require(len(matches) == 1, f'ambiguous dependency {key}')
        item = matches[0]
        source = item.get('source', 'workspace')
        if source == REGISTRY:
            require(registry.setdefault(key, item)['checksum'] == item['checksum'], f'conflicting package {key}')
            source = 'crates.io'
        elif source != 'workspace':
            pinned = re.fullmatch(r'git\+https://github.com/lab-emi/(RustEDA-Common|RustRCX|RustSpice)'
                                  r'\.git\?rev=([0-9a-f]{40})#\2', source)
            require(pinned, f'unknown source for {key}')
            repo = local('modules/' + pinned[1])
            # RustROAD locks two earlier revisions. Check the original license blob too.
            require(git('rev-parse', pinned[2] + ':LICENSE', repo=repo)
                    == git('rev-parse', 'HEAD:LICENSE', repo=repo), f'different license in {key}')
        deps = packages.setdefault(key, {'source': source, 'features': []})
        features = enabled.removesuffix(' (*)').split(',') if enabled.removesuffix(' (*)') else []
        deps['features'] = sorted(set(deps['features'] + features))
    require(packages, 'no target packages')
    return {'workspace': workspace, 'command': args, 'packages': packages}


def deposit(folder, body):
    require(0 < len(body) <= 2_000_000 and b'\0' not in body, 'invalid notice file')
    sha = hashlib.sha256(body).hexdigest()
    filename = folder / 'texts' / (sha + '.txt')
    if not filename.exists():
        filename.write_bytes(body)
    require(digest(filename) == sha, 'staged text changed')
    return sha


def registry_record(folder, directories, package, supplements):
    name, version = package['name'], package['version']
    key = f'{name}-{version}'
    require(re.fullmatch(r'[A-Za-z0-9._+-]+', key), 'invalid package name')
    archive = key + '.crate'
    source = next((p / archive for p in directories if (p / archive).is_file()
                   and digest(p / archive) == package['checksum']), None)
    require(source, f'no verified local archive for {key}')
    files = {}
    meta = None
    with tarfile.open(source, 'r|gz') as stream:
        for member in stream:
            if not member.isfile() or not member.name.startswith(key + '/'):
                continue
            path = member.name[len(key) + 1:]
            base = Path(path).name
            if path != 'Cargo.toml' and (not TERMS.fullmatch(base) or base.endswith('.rs')):
                continue
            require(member.size <= 2_000_000 and path not in files and '..' not in path.split('/')
                    and not Path(path).is_absolute(), f'invalid notice in {key}')
            body = stream.extractfile(member).read()
            if path == 'Cargo.toml':
                require(meta is None, 'duplicate manifest')
                meta = tomllib.loads(body.decode())['package']
            else:
                files[path] = deposit(folder, body)
    require(meta and meta['name'] == name and meta['version'] == version, f'wrong manifest in {key}')
    row = {'source': f'https://static.crates.io/crates/{name}/{archive}', 'sha256': package['checksum'],
           'declared_license': meta.get('license'), 'archive_notices': files}
    if meta.get('license-file'):
        require(meta['license-file'] in files, f'undeclared notice location for {key}')
    if key in supplements:
        extra = supplements[key]
        require(extra['license'] == meta.get('license'), f'changed license expression for {key}')
        row['supplement'] = extra
    elif not any(Path(f).name.lower().startswith(('license','licence','copying')) for f in files):
        row['review'] = 'No standalone license text located for this version.'
    return row


def collect(folder, target, cache):
    require(re.fullmatch(r'[A-Za-z0-9._-]+', target), 'expected a target triple')
    rights = manifest('rights')
    supplements = check_supplements(rights)
    require(rights['channels']['binary'] == rights['channels']['packages'] == 'hold', 'unexpected release state')
    for lock, sha in rights['locks'].items():
        require(digest(local(lock)) == sha, f'changed lockfile {lock}')
    require(not git('status', '--porcelain', '--ignore-submodules=none'), 'use a clean checkout')
    projects, revisions = {}, {}
    for path, files in rights['notices'].items():
        project = ROOT if path == '.' else local(path)
        key = 'RustEDA' if path == '.' else path
        revisions[key] = git('rev-parse', 'HEAD', repo=project)
        projects[key] = {}
        for file, sha in files.items():
            src = local(file, project)
            dest = folder / 'projects' / key / file
            require(digest(src) == sha, f'changed notice {key}/{file}')
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(src.read_bytes())
            require(digest(dest) == sha, 'changed project notice')
            projects[key][file] = sha
    registry = {}
    programs = {key: graph(path, pkg, target, flags, registry) for key, path, pkg, flags in targets()}
    (folder / 'texts').mkdir()
    directories = sorted(cache.glob('index.crates.io-*'))
    entries = {k: registry_record(folder, directories, v, supplements) for k,v in sorted(registry.items())}
    review = [k for k,v in entries.items() if 'review' in v or 'review' in v.get('supplement', {})]
    data = {'schema': 'rusteda.notice-review.v1', 'status': 'hold', 'target': target,
            'scope': 'Cargo normal edges including proc macros. No linked binary or external asset analysis.',
            'revisions': revisions, 'locks': rights['locks'], 'project_notices': projects,
            'holds': rights['holds'], 'programs': programs, 'crates': entries, 'review': review}
    (folder / 'index.json').write_text(json.dumps(data, sort_keys=True, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(dict(programs=len(programs), crates=len(entries), review=len(review),
                          texts=len(list((folder / 'texts').iterdir())), status='hold')))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', required=True)
    args = parser.parse_args()
    base = ROOT / '.work'
    base.mkdir(exist_ok=True)
    require(not base.is_symlink(), 'use a private local work directory')
    cache = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo')) / 'registry/cache'
    with tempfile.TemporaryDirectory(dir=base, prefix='notices-') as tmp:
        folder = Path(tmp) / 'review'
        folder.mkdir()
        collect(folder, args.target, cache)
        destination = base / ('notice-review-' + Path(tmp).name.split('-', 1)[1])
        require(not destination.exists(), 'review directory exists')
        folder.rename(destination)
        print(destination.relative_to(ROOT))
