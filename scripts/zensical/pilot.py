#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Build a private candidate from approved inputs. Verify it against a separate Material build."""
from __future__ import annotations

import gzip
from importlib.metadata import distribution
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import urljoin
from xml.etree import ElementTree

from bs4 import BeautifulSoup
import yaml

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_docs import materialize, redirects, reviewed
from publish_facts import publish
from release_data import DOMAIN, ROOT, SITE, digest, manifest, read, require
from release_site import audit_site, compare_search

TRIAL = ROOT / '.work/docs-zensical'
INDEX = 'search/search_index.json'


def snapshot(folder):
    return {f.relative_to(folder).as_posix(): digest(f) for f in folder.rglob('*') if f.is_file()}


def build(work, publication):
    candidate = publication['zensical']
    engine = distribution('zensical')
    require(candidate['deployment'] is False and engine.version == candidate['version'], 'unreviewed renderer')
    source = work / 'docs'
    source.mkdir()
    materialize(reviewed(publication), source)
    config = yaml.safe_load((ROOT/'docs/mkdocs.yml').read_bytes())
    config.update(nav=publication['nav'], docs_dir='docs', site_dir='site')
    config['theme']['variant'] = candidate['variant']
    require(config['theme']['custom_dir'] == 'overrides', 'unknown template path')
    for file in ('main.html', 'generated-data.html'):
        (work/'overrides').mkdir(exist_ok=True)
        shutil.copyfile(ROOT/'docs/overrides'/file, work/'overrides'/file)
    (work/'mkdocs.yml').write_text(yaml.safe_dump(config, sort_keys=False))
    subprocess.run([sys.executable, '-m', 'zensical', 'build', '--clean', '--strict', '-f', 'mkdocs.yml'],
                   cwd=work, timeout=180, check=True)
    site = work / 'site'
    require(not any(p.is_symlink() for p in site.rglob('*')), 'candidate contains a symlink')
    notice = next(f for f in engine.files if str(f).endswith('.dist-info/licenses/LICENSE.md'))
    shutil.copyfile(engine.locate_file(notice), site/'zensical-license.txt')
    return site


def search(site, publication):
    archive = {f['url'].removesuffix('index.html') for f in publication['files'] if f.get('archive')}
    native = read(site/'search.json')
    native['items'] = [r for r in native['items'] if r['location'].split('#')[0] not in archive]
    require(native['config']['lang'] == ['en'], 'unexpected language')
    legacy = read(SITE/INDEX)
    count = compare_search(legacy['docs'], native['items'])
    # Preserve page titles from front matter when the new index uses the first heading.
    titles = {row['location']: row['title'] for row in legacy['docs']}
    for row in native['items']:
        if '#' not in row['location']:
            row['title'] = titles[row['location']]
        require(row['title'] == titles[row['location']], 'search heading changed')
    (site/'search.json').write_text(json.dumps(native, ensure_ascii=False))
    # Keep the original API intact for clients that consume JSON directly.
    (site/'search').mkdir()
    shutil.copyfile(SITE/INDEX, site/INDEX)
    return count


def align_tabs(page, route, nav, destinations):
    # The classic theme picks the directory index in a group even when a different
    # page is listed first. Keep each tab pointed at the first page in the manifest.
    first = []
    for group in nav:
        (destination,) = group.values()
        while isinstance(destination, list):
            (destination,) = destination[0].values()
        first.append(destination if destination.startswith('https://') else destinations[destination])
    targets = iter(first)
    def replace(match):
        href = next(targets)
        base = '../' * route.count('/')
        url = href if href.startswith('https://') else (base + href or './')
        return match[1] + url + match[2]
    text, count = re.subn(r'(<a href=")[^"]*(" class="md-tabs__link")', replace, page.read_text())
    require(count == len(first), f'unknown tabs in {route}')
    page.write_text(text)


def compare(route, page, reference=SITE, domain=DOMAIN):
    before = BeautifulSoup((reference/route).read_text(), 'html.parser')
    after = BeautifulSoup(page.read_text(), 'html.parser')
    base = domain + route.removesuffix('index.html')
    def paths(doc, selector):
        return [(' '.join(a.get_text().split()), urljoin(base, a['href'])) for a in doc.select(selector)]
    for selector in ('nav.md-tabs a', 'nav.md-nav--primary a', 'link[rel=canonical]'):
        old, new = paths(before, selector), paths(after, selector)
        require(old == new, f'{route} changed navigation in {selector}')
    for selector in ('article [id]', 'article img[src]'):
        key = 'src' if 'img' in selector else 'id'
        def values(doc):
            return {urljoin(base, item[key]) if key == 'src' else item[key] for item in doc.select(selector)}
        delta = values(before) - values(after)
        require(not delta, f'{route} lost {selector} {sorted(delta)[:3]}')
    def body(doc):
        for link in doc.select('article .headerlink, article .md-content__button'):
            link.decompose()
        return ''.join(doc.article.stripped_strings).split()
    require(body(before) == body(after), f'{route} article text changed')


def exercise(work, publication):
    site = build(work, publication)
    redirects(publication, site)
    indexed = search(site, publication)
    (site/'sitemap.xml.gz').write_bytes(gzip.compress((site/'sitemap.xml').read_bytes(), mtime=0))
    def sitemap(root):
        tree = ElementTree.parse(root/'sitemap.xml')
        return sorted(node.text for node in tree.iterfind('.//{*}loc'))
    require(sitemap(site) == sitemap(SITE), 'sitemap differs')
    destinations = {f['destination']: f['url'].removesuffix('index.html')
                    for f in publication['files'] if f['kind'] == 'page'}
    for entry in publication['files']:
        if entry['kind'] == 'page':
            route = entry['url']
            align_tabs(site/route, route, publication['nav'], destinations)
            compare(route, site/route)
    config = dict(publication, theme_assets=publication['zensical']['theme_assets'],
                  generated={**publication['generated'], 'search.json': 'search'})
    summary = audit_site(site, config)
    summary.update(search_sections=indexed, version=publication['zensical']['version'], deployment=False)
    if TRIAL.exists():
        require(not TRIAL.is_symlink() and (TRIAL/'zensical-license.txt').is_file(), 'unrecognized candidate')
        TRIAL.rename(work/'previous')
    site.rename(TRIAL)
    return summary


def main():
    publish(True)
    publication = manifest('publication')
    require(SITE.resolve() == SITE and (SITE/'index.html').is_file(), 'build Material first')
    audit_site(SITE, publication)
    before = snapshot(SITE)
    try:
        with tempfile.TemporaryDirectory(dir=ROOT/'.work', prefix='pilot-') as tmp:
            report = exercise(Path(tmp), publication)
    finally:
        require(before == snapshot(SITE), 'pilot changed the production build')
    print(json.dumps(report, sort_keys=True))


if __name__ == '__main__':
    main()
