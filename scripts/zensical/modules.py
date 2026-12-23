#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Compare standalone sites in temporary directories, using separate Python environments."""

import argparse
from importlib.metadata import version
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import yaml

from pilot import INDEX, ROOT, align_tabs, compare, compare_search, manifest, read, require, snapshot
from audit_release import LOCKED_DOCS


def stage_sources(module, work):
    docs = module/'docs'
    prepare = docs/'_tools/pre_build.py'
    if prepare.is_file():
        subprocess.run([sys.executable, prepare, work], cwd=module, check=True, timeout=60)
        return
    config = yaml.safe_load((docs/'mkdocs.yml').read_bytes())
    require('hooks' not in config, f'unexpected site hooks in {module.name}')
    paths = subprocess.check_output(['git', 'ls-files', '-z', '--', '.'], cwd=docs)
    for name in paths.decode().split('\0'):
        if not name or Path(name).parts[0] in ('mkdocs.yml', 'requirements.in', 'requirements.txt', '_tools'):
            continue
        file = docs/name
        require(file.resolve() == file and file.is_file(), f'unsafe module input {name}')
        target = work/'docs'/name
        target.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(file, target)
    config.update(docs_dir='docs', site_dir='site')
    (work/'mkdocs.yml').write_text(yaml.safe_dump(config, sort_keys=False))


def check_browser(name, site, files, pages, mode):
    routes = sorted(pages)
    if mode == 'sample':
        selected = {'index.html'} | {p for p in routes if p.endswith('-report.html')}
        for marker in (b'<table', b'__codelineno-'):
            match = next((p for p in routes if p.endswith('index.html') and marker in (site/p).read_bytes()), None)
            if match:
                selected.add(match)
        routes = sorted(selected)
    payload = {'module': name, 'site': str(site), 'files': sorted(files),
               'routes': [p.removesuffix('index.html') for p in routes]}
    print(f'Inspecting {name} {site.name} in Chromium', flush=True)
    subprocess.run(['node', ROOT/'scripts/site-tests/audit.cjs', '--standalone'],
                   input=json.dumps(payload), text=True, timeout=600, check=True)


def compare_module(module, work, material_python, variant, browser=None):
    stage_sources(module, work)
    cfg = work/'mkdocs.yml'
    config = yaml.safe_load(cfg.read_bytes())
    post = module/'docs/_tools/post_build.py'
    check = ROOT/'modules/RustSTA/docs/_tools/check_site.py'
    name = module.name
    domain = f'https://lab-emi.github.io/{name}/'
    require(config['site_url'] == domain, f'unexpected site URL in {name}')
    baseline = work/'material'
    candidate = work/'site'
    destinations = {}
    for path in (work/'docs').rglob('*.md'):
        source = path.relative_to(work/'docs')
        target = source.parent if source.name in ('README.md', 'index.md') else source.with_suffix('')
        destinations[source.as_posix()] = target.as_posix() + '/' if target.parts else ''
    for engine, python, site in [('mkdocs', material_python, baseline), ('zensical', sys.executable, candidate)]:
        if engine == 'zensical':
            config['theme']['variant'] = variant
        config['site_dir'] = site.name
        cfg.write_text(yaml.safe_dump(config, sort_keys=False))
        subprocess.run([python, '-m', engine, 'build', '--clean', '--strict', '-f', cfg],
                       cwd=work, check=True, timeout=180)
        if post.exists():
            subprocess.run([sys.executable, post, site], cwd=module, check=True, timeout=60)
        require(not any(p.is_symlink() for p in site.rglob('*')), f'symlink in {name} output')
        if site == baseline:
            subprocess.run([python, module/'docs/_tools/package_material.py', site],
                           cwd=module, check=True, timeout=60)
            for source, output in [(module/'LICENSE', 'license.txt'), (module/'NOTICE', 'notice.txt'),
                                   (ROOT/'docs/site-notices.txt', 'site-notices.txt')]:
                require(source.read_bytes() == (site/output).read_bytes(), f'{name} missing {output}')
        else:
            for page in site.rglob('index.html'):
                align_tabs(page, page.relative_to(site).as_posix(), config['nav'], destinations)
        subprocess.run([sys.executable, check, site, '--site-prefix', f'/{name}/'], check=True, timeout=60)
    old = snapshot(baseline)
    new = snapshot(candidate)
    pages = {f for f in old if f.endswith('.html')}
    require('index.html' in pages and pages == {f for f in new if f.endswith('.html')}, f'{name} routes differ')
    for route in sorted(pages):
        if route.endswith('index.html'):
            compare(route, candidate/route, baseline, domain)
        elif route != '404.html':
            require(old[route] == new[route], f'{name} report differs at {route}')
    for file, sha in snapshot(work/'docs').items():
        if not file.endswith(('.md', '.html')):
            require(old.get(file) == new.get(file) == sha, f'{name} changed asset {file}')
    count = compare_search(read(baseline/INDEX)['docs'], read(candidate/'search.json')['items'])
    if browser:
        for site, files in [(baseline, old), (candidate, new)]:
            check_browser(name, site, files, pages, browser)
    return {'pages': len(pages), 'search_sections': count}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--material-python', type=Path, required=True)
    parser.add_argument('--browser', choices=('sample', 'full'), help='check both themes with Chrome and axe')
    args = parser.parse_args()
    material_python = args.material_python.absolute()
    check = 'from importlib.metadata import version;print(version("mkdocs-material"))'
    require(subprocess.check_output([material_python, '-c', check]).strip() == b'9.8.3', 'check Material pin')
    pilot = manifest('publication')['zensical']
    require(version('zensical') == pilot['version'] and pilot['deployment'] is False, 'unreviewed renderer')
    result = {}
    for folder in LOCKED_DOCS:
        if folder == '.':
            continue
        module = ROOT/folder
        with tempfile.TemporaryDirectory() as temp:
            result[module.name] = compare_module(module, Path(temp), material_python, pilot['variant'], args.browser)
    print(json.dumps(result, sort_keys=True))


if __name__ == '__main__':
    main()
