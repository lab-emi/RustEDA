#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Build a unified site using only approved inputs. Run from a recursive checkout."""
from __future__ import annotations

import argparse
from html import escape
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import quote, unquote, urlsplit

import yaml

from publish_facts import publish
from release_data import DOMAIN, ROOT, SITE, digest, git, local, manifest, require


def reviewed(publication):
    roots = [ROOT / 'docs', ROOT / 'apps/docs', *sorted(ROOT.glob('modules/Rust*/docs'))]
    found = set()
    for folder in roots:
        for path in folder.rglob('*'):
            require(not path.is_symlink(), f'symlink in docs: {path.name}')
            if path.is_file() and not ('__pycache__' in path.parts and path.suffix == '.pyc'):
                found.add(path.relative_to(ROOT).as_posix())
    excluded = set(publication['excluded'])
    configs = publication['configuration']
    files = {}
    seen = set()
    total = 0
    for entry in publication['files']:
        name, dest = entry['source'], entry['destination']
        require(entry['status'] == 'approved' and entry['kind'] in {'asset', 'page', 'download'},
                f'no publication approval for {name}')
        require(name not in excluded and name not in configs and dest not in seen,
                f'conflicting approval: {name}')
        path = local(name)
        require(path not in files and path.is_file() and digest(path) == entry['sha256'],
                f'input changed since review: {name}')
        require(name in found or name == 'LICENSE' or entry['kind'] == 'download',
                f'unexpected source {name}')
        require(dest == local(dest).relative_to(ROOT).as_posix(), 'invalid destination')
        if entry['kind'] == 'page':
            page = Path(dest)
            require(page.suffix == '.md' and path.suffix == '.md', 'invalid page')
            route = page.parent if page.name in ('README.md', 'index.md') else page.with_suffix('')
            require(str(route / 'index.html') == entry['url'], f'wrong URL: {name}')
        total += path.stat().st_size
        require(total <= 256 * 1024**2 and len(files) < 3000, 'publication budget exceeded')
        files[path] = dest
        seen.add(dest)
    for name, expected in {**configs, **publication['readmes']}.items():
        require(digest(local(name)) == expected, f'changed reviewed input: {name}')
    expected = set(configs) | excluded | {n.relative_to(ROOT).as_posix() for n in files if n.relative_to(ROOT).as_posix() in found}
    require(expected == found, f'unclassified or absent documentation: {sorted(expected ^ found)[:5]}')
    return files


def heading_fragment(path, fragment, *, site):
    """Match the same heading across GitHub and the site's collapsed punctuation."""
    if not fragment or path.suffix != '.md':
        return fragment
    from markdown.extensions.toc import slugify
    token = unquote(fragment)
    headings = re.findall(r'(?m)^#+ (.*)', path.read_text())
    pairs = [(slugify(t, '-'), re.sub(r'[^\w -]', '', t.lower()).replace(' ', '-')) for t in headings]
    matches = [slug if site else anchor for slug, anchor in pairs if token in (slug, anchor)]
    if not matches and site:
        # Explicit HTML ids are checked in the rendered output.
        return fragment
    require(len(matches) == 1, f'missing or ambiguous heading: {path.name}#{fragment}')
    return quote(matches[0])


def repository_url(path, revisions, fragment=''):
    require(path.is_relative_to(ROOT) and not any(p.startswith('.') for p in path.relative_to(ROOT).parts),
            f'link outside public tree: {path.name}')
    repo = next(r for r in revisions if path.is_relative_to(r))
    rel = path.relative_to(repo)
    if not path.exists() and str(rel).startswith(('crates/core/', 'crates/formats/', 'crates/apps/rusteda-cli/')):
        repo = ROOT / 'modules/RustEDA-Common'
        path = repo / rel
    require(path.exists(), f'broken repository link: {rel}')
    kind = 'tree' if path.is_dir() else 'blob'
    name = 'RustEDA' if repo == ROOT else repo.name
    href = f'https://github.com/lab-emi/{name}/{kind}/{revisions[repo]}/{quote(rel.as_posix())}'
    fragment = heading_fragment(path, fragment, site=False)
    return href + ('#' + fragment if fragment else '')


def materialize(files, stage):
    modules = [ROOT / 'modules' / m['name'] for m in manifest('claims')['modules']]
    revisions = {repo: git('rev-parse', 'HEAD', repo=repo) for repo in [*modules, ROOT]}

    def link(value, src, dest, html=False):
        url = urlsplit(value)
        if url.scheme or url.netloc or not url.path or url.path.startswith('/'):
            return value
        rel = unquote(url.path)
        target = (src.parent / rel).resolve()
        if target not in files:
            href = urlsplit(repository_url(target, revisions, url.fragment))
            return href._replace(query=url.query).geturl()
        fragment = heading_fragment(target, url.fragment, site=True)
        suffix = ('?' + url.query if url.query else '') + ('#' + fragment if fragment else '')
        output = stage / files[target]
        if html and output.suffix == '.md':
            output = output.parent if output.name in ('index.md', 'README.md') else output.with_suffix('')
            return os.path.relpath(output, dest.parent) + '/' + suffix
        return os.path.relpath(output, dest.parent) + suffix

    for src, relative in files.items():
        dest = local(relative, stage)
        dest.parent.mkdir(parents=True, exist_ok=True)
        if src.suffix != '.md':
            shutil.copyfile(src, dest)
            continue
        parts = re.split(r'(```.*?```|~~~.*?~~~)', src.read_text(), flags=re.S)
        for i in range(0, len(parts), 2):
            parts[i] = re.sub(r'\]\(([^\s)]+)\)', lambda m: '](' + link(m[1], src, dest) + ')', parts[i])
            parts[i] = re.sub(r'((?:href|src|srcset)=")([^"\s]+)(")',
                              lambda m: m[1] + link(m[2], src, dest, True) + m[3], parts[i])
        dest.write_text(''.join(parts))
    (stage / 'robots.txt').write_text(
        f'User-agent: *\nAllow: /\nSitemap: {DOMAIN}sitemap.xml\n# Context: {DOMAIN}llms.txt\n'
    )


def redirects(publication, site):
    pages = {f['url'] for f in publication['files'] if f['kind'] == 'page'}
    for old, destination in publication['redirects'].items():
        new, _, anchor = destination.partition('#')
        target = local(old, site)
        require(old.endswith('.html') and not target.exists() and new in pages
                and re.fullmatch(r'[a-z][a-z0-9-]+', anchor),
                f'invalid redirect {old} to {destination}')
        target.parent.mkdir(parents=True, exist_ok=True)
        canonical = escape(DOMAIN + new.removesuffix('index.html'), quote=True)
        relative = escape(os.path.relpath(local(new, site), target.parent) + '#' + anchor, quote=True)
        target.write_text(
            '<!doctype html><html lang="en"><meta charset="utf-8"><title>Page moved</title>'
            '<meta name="robots" content="noindex,follow">'
            f'<link rel="canonical" href="{canonical}">'
            f'<meta http-equiv="refresh" content="0;url={relative}">'
            f'<p><a href="{relative}">Open the updated guide</a></p></html>\n'
        )


def omit_unused_assets(publication, site, languages):
    """Only the English worker is bundled. Require another review for any other setup."""
    require(languages == ['en'], 'review search assets before enabling another language')
    for name, fingerprint in publication['unused_theme_assets'].items():
        require(name.startswith('assets/javascripts/lunr/') or name == 'assets/images/favicon.png',
                'unexpected theme exclusion')
        path = local(name, site)
        require(path.is_file() and digest(path) == fingerprint, f'changed unused theme asset {name}')
        path.unlink()


def prepare(publication, stage, site):
    files = reviewed(publication)
    materialize(files, stage)
    config = yaml.safe_load((ROOT / 'docs/mkdocs.yml').read_text())
    config['theme']['custom_dir'] = str(ROOT / 'docs/overrides')
    config.update(docs_dir=str(stage), site_dir=str(site), nav=publication['nav'])
    generated = stage.parent / 'mkdocs-unified.yml'
    generated.write_text(yaml.safe_dump(config, sort_keys=False))
    subprocess.run([sys.executable, '-m', 'mkdocs', 'build', '--strict', '-f', str(generated)],
                   check=True, timeout=180)
    redirects(publication, site)
    archive = {f['url'].removesuffix('index.html') for f in publication['files'] if f.get('archive')}
    search = site / 'search/search_index.json'
    data = json.loads(search.read_text())
    omit_unused_assets(publication, site, data['config']['lang'])
    data['docs'] = [d for d in data['docs'] if d['location'].split('#')[0] not in archive]
    search.write_text(json.dumps(data, ensure_ascii=False, separators=(',', ':')))


def build(site):
    publish(True)
    publication = manifest('publication')
    work = ROOT / '.work'
    work.mkdir(exist_ok=True)
    require(not work.is_symlink() and site.parent == work and site.name.startswith('docs-')
            and site.name != 'docs-source' and not site.is_symlink(), 'choose .work/docs-<name>')
    with tempfile.TemporaryDirectory(dir=work, prefix='build-') as tmp:
        stage, out = Path(tmp) / 'source', Path(tmp) / 'site'
        stage.mkdir()
        prepare(publication, stage, out)
        from release_site import audit_site
        print(json.dumps(audit_site(out, publication), sort_keys=True))
        for source, dest in [(stage, work / 'docs-source'), (out, site)]:
            if dest.exists():
                require(not dest.is_symlink() and (dest / ('index.md' if source == stage else 'index.html')).is_file(),
                        f'unrecognized previous output at {dest}')
                dest.rename(Path(tmp) / ('old-' + dest.name))
            source.rename(dest)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=SITE)
    try:
        build(parser.parse_args().output.absolute())
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f'documentation: {error}')
