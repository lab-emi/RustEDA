# SPDX-License-Identifier: Apache-2.0
"""Validate the exported site, including the search index and retrieval digests."""
from __future__ import annotations

import gzip
from html import unescape
import json
from pathlib import Path
import re
from urllib.parse import unquote, urljoin, urlsplit
import xml.etree.ElementTree as ET

from bs4 import BeautifulSoup
import yaml

from release_data import DOMAIN, ROOT, digest, git, local, read, require

HOME = re.compile(
    r'(?i)/(?:users|home|root|mnt|volumes|private/(?:tmp|var)|var/(?:folders|tmp)|opt/homebrew|tmp)/'
    r'|[a-z]:/+users/|file:///'
)
RETIRED = re.compile(
    r'(?i)\b(?:clean[- ]room|independent implementation|pure[- ]rust|(?:0|zero)[- ]python|drop[- ]in|'
    r'(?:signoff|foundry)[- ]grade|certified|verified silicon|0 false negatives|IC3|Fmax|VF2|'
    r'apple m6 verified|beating Amdahl|306 (?:total|geometric|rule))\b|'
    r'(?:51\.6|2\.86|11\.92)\s*%|351\.7\s*ms|89,051|21\.1[×x]?[–-]28\.9|28\.93×'
)
BANNED = re.compile(r'(?i)claude|anthropic|co-authored-by')
MATH = re.compile(r'\\(?:begin\{|frac\{|sqrt\{|times\b|[([])|\$\$|\$[^ $\n][^$\n]*?\$')
LINKS = re.compile(r'\]\(([^\s)]+)\)|(?:href|src|srcset)="([^"\s]+)"')


def privacy(text, name):
    s = text
    for _ in range(3):
        s = unquote(unescape(s))
        s = re.sub(r'\\u00([0-9a-f]{2})', lambda m: chr(int(m[1], 16)), s, flags=re.I)
    s = re.sub(r'\\+/', '/', s).replace('\\', '/')
    require(not HOME.search(s.replace('https://api.github.com/users/', '')), f'{name} contains a local path')


def claims(text, name):
    # This retained URL names the original campaign. It is not a product claim.
    text = text.replace('phase10-pure-rust-campaign', 'historical-url')
    match = RETIRED.search(text)
    if match:
        raise ValueError(f'{name} contains retired language: {match[0]}')
    if 'rustdrc' in str(name).lower():
        require('hilbert' not in text.lower(), f'{name} scheduler description')


def markdown_links(text):
    text = re.sub(r'(?ms)^```.*?^```|^~~~.*?^~~~|`[^`\n]*`', '', text)
    return [a or b for a, b in LINKS.findall(text)]


def check_nav(publication):
    tabs = ['Start', 'AI & Agents', 'Guides', 'Tools', 'Evidence', 'Project']
    groups = publication['nav']
    require(len(groups) == len(tabs) and all(list(g) == [k] for g, k in zip(groups, tabs)),
            'unexpected navigation groups')
    pages = {f['destination'] for f in publication['files'] if f['kind'] == 'page'}
    seen = set()

    def visit(items):
        require(isinstance(items, list) and items, 'empty navigation group')
        labels = set()
        for item in items:
            require(isinstance(item, dict) and len(item) == 1, 'invalid navigation item')
            label, route = next(iter(item.items()))
            require(label.strip() and label not in labels, 'duplicate navigation label')
            labels.add(label)
            if isinstance(route, list):
                visit(route)
            else:
                require(route in pages and route not in seen, f'missing or duplicate page {route}')
                seen.add(route)
    for group, tab, count in zip(groups, tabs, (6, 8, 8, 27, 6, 9), strict=True):
        before = len(seen)
        visit(group[tab])
        require(len(seen) - before == count, f'unexpected entry count under {tab}')
    require(len(seen) <= 70, 'too many navigation entries')
    return len(seen)


def check_sources(publication):
    check_community(publication)
    for v in publication['files']:
        p = local(v['source'])
        if v['kind'] == 'page':
            text = p.read_text()
            if text.startswith('---'):
                parts = text.split('\n---\n', 1)
                require(len(parts) == 2, f'unclosed frontmatter {p.name}')
                meta = yaml.safe_load(parts[0][3:])
                require(isinstance(meta, dict) and meta.get('archive', False) is v['archive'],
                        f'metadata mismatch {p.name}')
            else:
                require(not v['archive'], f'missing archive flag {p.name}')
        if p.suffix in {'.svg', '.md', '.txt', '.html'}:
            claims(p.read_text(), v['source'])
    for filename in ['generate_diagrams.py', 'generate_brand.py', 'publish_facts.py', 'build_docs.py']:
        claims((ROOT / 'scripts' / filename).read_text(), filename)


def check_community(publication):
    files = publication['community']
    require(set(files) == {'CONTRIBUTING.md', 'SECURITY.md', 'CODE_OF_CONDUCT.md', 'RELEASING.md'}, 'community guide set')
    for name, fingerprint in files.items():
        guide = local(name)
        require(digest(guide) == fingerprint, f'changed guide {name}')
        text = guide.read_text()
        privacy(text, name)
        claims(text, name)
        require(not BANNED.search(text), f'attribution in {name}')
        for href in markdown_links(text):
            url = urlsplit(href)
            if not url.scheme:
                require(local(unquote(url.path)).exists(), f'broken link in {name}')
    require(any(f['source'] == f['destination'] == 'CITATION.cff' and f['kind'] == 'download'
                for f in publication['files']), 'missing citation download')
    raw = local('CITATION.cff').read_text()
    privacy(raw, 'CITATION.cff')
    cite = yaml.safe_load(raw)
    require(not BANNED.search(raw) and cite['title'] == 'RustEDA' and cite['license'] == 'Apache-2.0'
            and cite['cff-version'] == '1.2.0' and cite['type'] == 'software'
            and cite['repository-code'] == 'https://github.com/lab-emi/RustEDA'
            and cite['url'] == DOMAIN and cite['authors'] == [{'name': 'RustEDA contributors'}],
            'wrong citation identity')


def check_outline(name, body, repo):
    words = len(body.split())
    if name == 'RustEDA':
        require(words <= 1200, 'suite README exceeds 1200 words')
        if words > 1000:
            print(f'warning: suite README has {words} words')
        ratios = re.compile(r'\d+(?:\.\d+)?(?:×|x\b|%)')
        require(not ratios.search(body.split('## ', 1)[0]) and len(ratios.findall(body)) <= 10,
                'too many ratios or a first-screen ratio')
        return
    require(350 <= words <= 650, f'{name} README length: {words}')
    require(re.findall(r'(?m)^## (.+)$', body) == [
        'What it does', 'Try it', 'Use it with other tools', 'How it is checked', 'Results',
        'Limits', 'Acknowledgements', 'Contribute and license'], f'{name} sections')
    results = body.split('## Results\n')[1].split('## Limits')[0].strip()
    require(1 <= len(results.splitlines()) <= 5, f'{name} results length')
    blocks = re.findall(r'(?ms)^```console(,lab)?\n(.+?)^```$', body)
    require(blocks and len(blocks) == body.count('```console'), f'{name} console blocks')
    ci = '\n'.join(path.read_text() for path in (repo / '.github/workflows').glob('*.yml'))
    for lab, block in blocks:
        commands = block.strip().splitlines()
        require(commands and all(line.startswith('$ ') for line in commands), f'{name} untested example')
        if name == 'RustSTA' and not lab:
            harness = repo / 'crates/apps/ruststa-cli/tests/docs_examples.rs'
            require('readme_console_blocks_run_and_match_envelopes' in harness.read_text(), 'RustSTA README tests')
        else:
            for line in commands:
                require(line[2:] in ci, f'{name} missing CI command {line}')


def check_markdown_links(path, repo, body):
    """Check repository-relative links and pass site URLs to the rendered-site audit."""
    links = []
    for href in markdown_links(body):
        url = urlsplit(href)
        if href.startswith(DOMAIN):
            links.append(('index.html', href))
        elif not url.scheme and not url.netloc:
            target = (path.parent / unquote(url.path)).resolve() if url.path else path
            require(target.is_relative_to(repo) and target.exists(), f'{path} dead link {href}')
            if url.fragment and target.suffix.lower() == '.md' and target.is_file():
                text = body if target == path else target.read_text()
                ids = {re.sub(r'[^\w -]', '', m.lower()).replace(' ', '-')
                       for m in re.findall(r'(?m)^#+ (.*)', text)}
                require(unquote(url.fragment) in ids, f'{path} dead anchor {href}')
    return links


def check_readmes(publication):
    logos = set()
    links = []
    require(len(publication['readmes']) == 14, 'missing README')
    for source in publication['readmes']:
        path = local(source)
        name = path.parent.name if path.parent != ROOT else 'RustEDA'
        slug = name.lower()
        body = path.read_text()
        check_outline(name, body, path.parent)
        claims(body, name)
        privacy(body, name)
        require(not BANNED.search(body), f'prohibited attribution in {name}')
        doc = BeautifulSoup(body, 'html.parser')
        for end, width in [('banner.gif', '1200'), ('wordmark.svg', '360')]:
            images = [i for i in doc.select('img[src]') if i['src'].endswith(f'{slug}-{end}')]
            require(len(images) == 1 and images[0].get('width') == width and 'height' not in images[0].attrs
                    and images[0].get('alt', '').strip(), f'{name} image dimensions and description')
        require(doc.select_one('picture source[media="(prefers-reduced-motion: reduce)"]'), name)
        assets = path.parent / 'docs/assets'
        logo = assets / f'{slug}-logo.svg'
        logos.add(digest(logo))
        require(ET.parse(logo).getroot().get('viewBox') == '0 0 256 256', name + ' logo')
        gif = (assets / f'{slug}-banner.gif').read_bytes()
        require(gif[:3] == b'GIF' and gif[6:10] == b'\xb0\x04\x90\x01' and len(gif) < 750000,
                f'{name} banner')
        require(ET.parse(assets / f'{slug}-banner.svg').getroot().get('viewBox') == '0 0 1200 400',
                name + ' static banner')
        links.extend(check_markdown_links(path, path.parent, body))
        for item in git('ls-files', '-z', '--', '*.md', repo=path.parent).split('\0'):
            if item and item != path.name:
                nested = local(item, path.parent)
                links.extend(check_markdown_links(nested, path.parent, nested.read_text()))
    require(len(logos) == 14, 'logo reuse')
    return links


def check_link(name, href, allowed, anchors):
    if href.startswith(('mailto:', 'tel:', 'data:')):
        return
    url = urlsplit(urljoin(DOMAIN + name, href))
    require(url.scheme in ('http', 'https') and url.netloc and not re.search(r'\s', href), f'URL {href}')
    domain = urlsplit(DOMAIN)
    if url.netloc == 'github.com' and url.path.startswith('/lab-emi/'):
        match = re.fullmatch(r'/lab-emi/(Rust[\w-]+)/(blob|tree)/[^/]+/(.+)', url.path)
        if match:
            repo = ROOT if match[1] == 'RustEDA' else local('modules/' + match[1])
            file = local(unquote(match[3]), repo)
            require(file.is_file() if match[2] == 'blob' else file.is_dir(), f'{name} missing source {href}')
            if url.fragment and file.suffix == '.md':
                ids = {re.sub(r'[^\w -]', '', t.lower()).replace(' ', '-')
                       for t in re.findall(r'(?m)^#+ (.*)', file.read_text())}
                require(unquote(url.fragment) in ids, f'{name} missing source anchor {href}')
    if url.netloc != domain.netloc:
        return
    path = unquote(url.path)
    require(path.startswith(domain.path), f'{name} out-of-scope link {href}')
    target = path.removeprefix(domain.path)
    if not target or target.endswith('/'):
        target += 'index.html'
    require(target in allowed, f'{name} broken link {href}')
    if url.fragment and target in anchors:
        fragment = unquote(url.fragment)
        require(fragment in anchors[target], f'{name} missing anchor {href}')


def check_notes(article, redirects):
    """Reconstruct retired routes from the file links, independently of fragment names."""
    routes, revisions = {}, {}
    for link in article.select('a[id^="note-"][href]'):
        source = re.fullmatch(r'https://github\.com/lab-emi/(Rust[\w-]+)/blob/([0-9a-f]{40})/'
                              r'(apps/)?docs/(.+)', link['href'])
        require(source and link.get_text(strip=True), f'invalid archive link {link["id"]}')
        repo, revision, apps, name = source.groups()
        require(bool(apps) == (repo == 'RustEDA'), f'wrong archive repository {name}')
        if repo not in revisions:
            path = ROOT if apps else local('modules/' + repo)
            revisions[repo] = git('rev-parse', 'HEAD', repo=path)
        require(revision == revisions[repo], f'unpinned archive link {name}')
        if name.endswith('.md'):
            path = Path(name)
            folder = path.parent if path.name in ('README.md', 'index.md') else path.with_suffix('')
            name = str(folder / 'index.html')
        route = ('workbench' if apps else 'modules/' + repo.lower()) + '/' + name
        require(route not in routes, f'duplicate archive link {route}')
        routes[route] = 'archive/index.html#' + link['id']
    require(len(set(routes.values())) == len(routes), 'ambiguous archive anchor')
    require(set(routes.values()) == set(redirects.values()), 'missing archive anchor')
    for old, dest in redirects.items():
        # Consumer copies of shared specs now use the Common specification.
        original = re.sub(r'^(?:modules/rust(?:sta|sys)|workbench)/specs/',
                          'modules/rusteda-common/specs/', old)
        require(dest == routes.get(original, routes.get(old)), f'wrong archive source for {old}')


def check_html(name, text, anchors, links, contents, publication):
    page = BeautifulSoup(text, 'html.parser')
    if name != '404.html':
        links.extend((name, v[attr]) for attr in ('src', 'href', 'srcset')
                     for v in page.select(f'[{attr}]') if v[attr])
    canonical = [link['href'] for link in page.select('link[rel=canonical][href]')]
    if name in publication['redirects']:
        dest = publication['redirects'][name]
        path, _, anchor = dest.partition('#')
        refresh = page.select_one('meta[http-equiv=refresh]')
        fallback = page.select('a[href]')
        require(anchor and canonical == [DOMAIN + path.removesuffix('index.html')]
                and len(fallback) == 1 and refresh and refresh['content'] == '0;url=' + fallback[0]['href']
                and urljoin(DOMAIN + name, fallback[0]['href']) == DOMAIN + dest,
                f'invalid redirect {name}')
        return
    if name == '404.html':
        return
    require(canonical == [DOMAIN + name.removesuffix('index.html')], f'canonical URL {name}')
    anchors[name] = {node['id'] for node in page.select('[id]')}
    article = page.select_one('article')
    require(article is not None, f'no article in {name}')
    if name == 'archive/index.html':
        check_notes(article, publication['redirects'])
    plain = article.get_text(' ', strip=True)
    require(plain and plain not in contents, f'{name} duplicates {contents.get(plain)}')
    contents[plain] = name
    require(not re.search(r'---\s*(?:title|description):', plain), f'raw frontmatter {name}')
    claims(plain, name)
    require(not BANNED.search(text), f'prohibited metadata in {name}')
    for code in article.select('code, pre'):
        code.decompose()
    match = MATH.search(article.get_text(' ', strip=True))
    if match:
        raise ValueError(f'{name} raw formula {match[0][:50]}')
    meta = [json.loads(t.string) for t in page.select('script[type="application/ld+json"]')]
    if name == 'index.html':
        require([v.get_text(strip=True) for v in page.select('.md-tabs__link')] ==
                [next(iter(g)) for g in publication['nav']], 'rendered navigation differs')
        require(len(article.select('.eda-home h1, .eda-home h2')) == 8, 'home section count')
        require(any(m['@type'] == 'SoftwareApplication' for m in meta), 'missing product metadata')
        require(page.select_one('meta[property="og:image"]')['content'] ==
                DOMAIN + 'assets/rusteda-og-card.png', 'preview image')
    if name == 'faq/index.html':
        require(any(m['@type'] == 'FAQPage' for m in meta), 'missing FAQ metadata')


def compare_search(reference, candidate):
    """Require the same searchable text per section across both renderers."""
    def sections(rows):
        result = {}
        for row in rows:
            location = row['location']
            require(location not in result and row['title'].strip(), f'invalid search entry {location}')
            text = BeautifulSoup(row['text'], 'html.parser').get_text(' ', strip=True)
            result[location] = ' '.join(text.split())
        return result
    expected = sections(reference)
    require(expected and expected == sections(candidate), 'search sections or text changed')
    return len(expected)


def audit_site(site, publication):
    check_sources(publication)
    links = check_readmes(publication)
    entries = publication['files']
    files = {f.get('url', f['destination']) for f in entries}
    require(len(files) == len(entries), 'duplicate output')
    allowed = files | set(publication['redirects']) | set(publication['generated']) | set(publication['theme_assets'])
    found = set()
    for path in site.rglob('*'):
        require(not path.is_symlink(), f'symlink in export {path.name}')
        if path.is_file():
            found.add(path.relative_to(site).as_posix())
    require(allowed == found, f'unapproved or missing outputs: {sorted(allowed ^ found)[:5]}')
    nav = check_nav(publication)
    for name, fingerprint in publication['theme_assets'].items():
        require(digest(local(name, site)) == fingerprint, f'changed theme asset {name}')
    for entry in entries:
        if entry['kind'] != 'page':
            require(digest(local(entry['destination'], site)) == entry['sha256'],
                    f'changed asset {entry["source"]}')
    anchors, contents = {}, {}
    total = 0
    for name in sorted(found):
        path = local(name, site)
        size = path.stat().st_size
        total += size
        require(size <= 8 * 1024**2 and total <= 256 * 1024**2, 'export budget exceeded')
        if name == 'sitemap.xml.gz':
            with gzip.open(path) as f:
                require(f.read(8 * 1024**2) == (site / 'sitemap.xml').read_bytes(), 'invalid sitemap')
            continue
        if path.suffix in ('.gif', '.png', '.jpg', '.woff2'):
            continue
        text = path.read_text()
        privacy(text, name)
        if path.suffix == '.html':
            check_html(name, text, anchors, links, contents, publication)
    for name in ['llms.txt', 'llms-full.txt']:
        text = (site / name).read_text()
        require(len(text) > (10000 if name == 'llms-full.txt' else 1000), f'truncated {name}')
        require(name != 'llms.txt' or len(text.splitlines()) < 100, 'retrieval index length')
        for href in markdown_links(text):
            require(href.startswith('https://'), f'{name} non-absolute link {href}')
            links.append((name, href))
    require('Sitemap:' in (site / 'robots.txt').read_text(), 'missing sitemap')
    archive = {f['url'].removesuffix('index.html') for f in entries if f.get('archive')}
    for url in archive:
        require('noindex' in (site / url / 'index.html').read_text(), f'indexed archive {url}')
    for row in read(site / 'search/search_index.json')['docs']:
        require(row['location'].split('#')[0] not in archive, 'historical entry in search')
        links.append(('index.html', DOMAIN + row['location']))
    for name, href in links:
        check_link(name, href, allowed, anchors)
    return dict(pages=len(contents), navigation=nav, redirects=len(publication['redirects']),
                links=len(links), files=len(found))
