#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Inventory source trees and run the pre-distribution checks without packaging anything."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from audit_release import inventory
from release_data import ROOT, digest, git, local, manifest, read, require


def tracked(repo, rev):
    """Record the exact Git tree, including symlinks and submodule commits."""
    raw = subprocess.check_output(['git', 'ls-tree', '-rz', '--full-tree', rev], cwd=repo, timeout=60)
    records = {}
    for entry in raw.rstrip(b'\0').split(b'\0'):
        head, name = entry.decode('utf-8').split('\t', 1)
        mode, kind, oid = head.split()
        require(kind in ('commit', 'blob') and name not in records, 'unexpected tree entry')
        records[name] = {'mode': mode, 'object': oid}
    return records


def run(folder, key, repo, command):
    output = folder / key
    with output.open('wb') as stdout, (folder / (key + '.log')).open('wb') as stderr:
        code = subprocess.run(command, cwd=repo, stdout=stdout, stderr=stderr, timeout=600).returncode
    result = {'exit': code, 'stdout_sha256': digest(output), 'stderr_sha256': digest(folder / (key + '.log'))}
    if key.startswith('reuse') and code in (0, 1):
        report = read(output, size=32_000_000)
        require(report['summary']['compliant'] is (code == 0), 'inconsistent REUSE exit')
        result['summary'] = report['summary']
        result['findings'] = report['non_compliant']
    return result


def package_paths(text):
    """Cargo also lists generated files, which have no blob in the Git inventory."""
    paths = text.splitlines()
    require(len(paths) == len(set(paths)) and 'Cargo.toml' in paths, 'invalid package list')
    for path in paths:
        require(not Path(path).is_absolute() and '\\' not in path
                and not set(path.split('/')) & {'', '.', '..'}, 'invalid package path')
    return paths


def package_lists(workspace, folder, metadata, findings):
    """List each member separately. A workspace-wide list loses package boundaries."""
    out = folder / 'packages'
    out.mkdir()
    members = set(metadata['workspace_members'])
    missing = set(findings['missing_copyright_info']) | set(findings['missing_licensing_info'])
    packages = {}
    for item in metadata['packages']:
        if item['id'] not in members:
            continue
        name, version = item['name'], item['version']
        require(name and Path(name).name == name and name not in packages, 'duplicate or invalid member')
        key = name + '.txt'
        info = run(out, key, workspace, [
            'cargo', 'package', '--list', '--locked', '--offline', '--all-features',
            '--package', f'{name}@{version}',
        ])
        info.update(version=version, publish=item['publish'], license=item['license'],
                    manifest=str(Path(item['manifest_path']).relative_to(workspace)))
        if not info['exit']:
            paths = package_paths((out / key).read_text(encoding='utf-8'))
            info['paths'] = paths
            info['root_notices'] = sorted(set(paths) & {'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md'})
            info['ptx'] = [p for p in paths if p.lower().endswith('.ptx')]
            base = Path(info['manifest']).parent
            info['reuse_findings'] = [p for p in paths if (base / p).as_posix() in missing]
        packages[name] = info
    require(members and len(packages) == len(members), 'incomplete package inventory')
    return {'exit': int(any(p['exit'] for p in packages.values())), 'members': packages}


def review(repo, folder, offline):
    folder.mkdir()
    rev = git('rev-parse', 'HEAD', repo=repo)
    workspace = ROOT / 'apps' if repo == ROOT else repo
    policy = workspace / 'deny.toml'
    if not policy.is_file():
        policy = ROOT / 'scripts/distribution-deny.toml'
    flags = ['--locked', '--all-features'] + (['--offline'] if offline else [])
    checks = {
        'metadata': run(folder, 'metadata', workspace,
                        ['cargo', 'metadata', '--format-version', '1', *flags]),
        'tree': run(folder, 'tree', workspace, ['cargo', 'tree', '--workspace', *flags]),
        'deny': run(folder, 'deny', workspace,
                    ['cargo', 'deny', *flags, '--workspace', '--config', str(policy), 'check']),
    }
    # REUSE must see the tracked tree, without installed PDKs, nested module
    # checkouts or private logs. Inspect the workbench on its own as well.
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        clone = Path(tmp) / 'source'
        subprocess.run(['git', 'clone', '--quiet', '--shared', '--no-recurse-submodules',
                        '--', str(repo), str(clone)], check=True, timeout=180)
        require(git('rev-parse', 'HEAD', repo=clone) == rev, 'checkout changed during review')
        cmd = ['reuse', '--no-multiprocessing', '--root', '.', 'lint', '--json']
        checks['reuse'] = run(folder, 'reuse', clone, cmd)
        if repo == ROOT:
            checks['reuse-apps'] = run(folder, 'reuse-apps', clone / 'apps', cmd)
    findings = checks.get('reuse-apps', checks['reuse']).get('findings')
    if checks['metadata']['exit'] == 0 and findings is not None:
        metadata = read(folder / 'metadata', size=64_000_000)
        checks['package-list'] = package_lists(workspace, folder, metadata, findings)
    else:
        checks['package-list'] = {'exit': 1, 'reason': 'metadata or REUSE report unavailable'}
    require(git('rev-parse', 'HEAD', repo=repo) == rev, 'HEAD changed during review')
    return {'revision': rev, 'tree': tracked(repo, rev), 'checks': checks,
            'deny_policy': str(policy.relative_to(ROOT)), 'policy_sha256': digest(policy)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--offline', action='store_true', help='use cached crates and advisory data')
    args = parser.parse_args()
    require(not git('status', '--porcelain', '--ignore-submodules=none'), 'use a clean checkout')
    inventory()
    work = ROOT / '.work'
    work.mkdir(exist_ok=True)
    require(not work.is_symlink(), 'use a private local work directory')
    dest = Path(tempfile.mkdtemp(dir=work, prefix='distribution-'))
    print(dest.relative_to(ROOT), flush=True)
    rights = manifest('rights')
    data = {'schema': 'rusteda.source-review.v1', 'offline': args.offline,
            'channels': rights['channels'], 'holds': rights['holds'], 'repositories': {}}
    failures = []
    for path in rights['notices']:
        if path == 'apps':
            continue
        repo = ROOT if path == '.' else local(path)
        key = 'RustEDA' if path == '.' else repo.name
        info = review(repo, dest / key, args.offline)
        data['repositories'][key] = info
        failed = [check for check, record in info['checks'].items() if record['exit']]
        failures.extend(key + '/' + check for check in failed)
        print(key, len(info['tree']), ', '.join(failed) if failed else 'checks passed', flush=True)
    require(len(data['repositories']) == 14, 'incomplete review')
    require(not git('status', '--porcelain', '--ignore-submodules=none'), 'checkout changed during review')
    data['failed_checks'] = failures
    (dest / 'index.json').write_text(json.dumps(data, sort_keys=True, indent=2, ensure_ascii=False) + '\n')
    print('Packages and binaries remain on hold. Review index.json before preparing artifacts.')
    return int(bool(failures))


if __name__ == '__main__':
    raise SystemExit(main())
