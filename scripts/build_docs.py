#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Build the unified, static documentation site from the pinned module trees."""
from __future__ import annotations

import argparse
import re
import shutil
import subprocess
from pathlib import Path
from urllib.parse import quote, unquote, urlsplit

import yaml

ROOT = Path(__file__).resolve().parents[1]
MODULES = (
    'RustSchem',
    'RustSys',
    'RustSim',
    'RustROAD',
    'RustSRAM',
    'RustSTA',
    'RustRCX',
    'RustEMS',
    'RustSpice',
    'RustDRC',
    'RustLVS',
    'RustLayout',
    'RustEDA-Common',
)
SITE_URL = 'https://lab-emi.github.io/RustEDA/'
MAX_FILES = 3000
MAX_BYTES = 256 * 1024 * 1024
SUFFIXES = {'.md', '.html', '.svg', '.gif', '.png', '.jpg', '.css', '.js', '.json', '.time', '.txt'}

# Preserve source snapshots and correctness fixtures without republishing retired
# performance data in the active static documentation site.
RETIRED_BENCHMARK_ASSETS = frozenset(path.resolve() for path in [
    ROOT / "apps/docs/flow/research/provenance.json",
    ROOT / "apps/docs/flow/verification/flow-results.json",
    *(ROOT / "modules/RustROAD/docs/evidence").rglob("*"),
    *(ROOT / "docs/benchmarks").glob("*.json"),
] if path.suffix in {".time", ".json"})


def git_head(repo):
    return subprocess.check_output(['git', '-C', str(repo), 'rev-parse', 'HEAD'], text=True).strip()


def generate_robots_txt() -> str:
    return (
        "# RustEDA Documentation Site — Open-source chip design tools\n"
        "# Traditional search engines and AI retrieval crawlers are welcome.\n"
        "User-agent: *\n"
        "Allow: /\n"
        "\n"
        "User-agent: Googlebot\n"
        "Allow: /\n"
        "\n"
        "User-agent: Bingbot\n"
        "Allow: /\n"
        "\n"
        "User-agent: GPTBot\n"
        "Allow: /\n"
        "\n"
        "User-agent: OAI-SearchBot\n"
        "Allow: /\n"
        "\n"
        "User-agent: ChatGPT-User\n"
        "Allow: /\n"
        "\n"
        "User-agent: ClaudeBot\n"
        "Allow: /\n"
        "\n"
        "User-agent: Claude-Web\n"
        "Allow: /\n"
        "\n"
        "User-agent: Google-Extended\n"
        "Allow: /\n"
        "\n"
        "User-agent: PerplexityBot\n"
        "Allow: /\n"
        "\n"
        "User-agent: ExaBot\n"
        "Allow: /\n"
        "\n"
        "User-agent: Applebot-Extended\n"
        "Allow: /\n"
        "\n"
        f"Sitemap: {SITE_URL}sitemap.xml\n"
        f"# LLM index: {SITE_URL}llms.txt\n"
        f"# Full LLM digest: {SITE_URL}llms-full.txt\n"
    )


def generate_llms_txt() -> str:
    lines = [
        "# RustEDA",
        "",
        "> Chip design with the checks inside the loop.",
        "",
        "RustEDA is research software implemented in Rust. Native checks cover a subset of the rules.",
        "Use an independent reference flow before accepting a candidate.",
        "IHP SG13G2 and SKY130A support small digital examples. GF180MCU D is a preview.",
        "Never treat skipped checks, a partial result or an absent metric as a pass.",
        "",
        "## Start here",
    ]
    for label, path in [
        ("Run a design", "flows"),
        ("Install process data", "pdks"),
        ("Check scope and limitations", "verification"),
        ("Mixed-signal simulation", "mixed-signal"),
        ("What Changed in Our Numbers", "errata"),
        ("Source credits and independence", "independence-and-sources"),
    ]:
        lines.append(f"- [{label}]({SITE_URL}{path}/)")
    lines += ["", "## Modules"]
    lines.extend(f"- [{name}]({SITE_URL}modules/{name.lower()}/)" for name in MODULES)
    return "\n".join(lines) + "\n"


def generate_llms_full_txt() -> str:
    sections = [generate_llms_txt()]
    for path in ("flows", "pdks", "mixed-signal", "verification", "faq",
                 "errata", "independence-and-sources"):
        source = (ROOT / "docs" / (path + ".md")).read_text()
        source = re.sub(r"^---\n.*?\n---\n", "", source, count=1, flags=re.S)

        def absolute(match):
            target = match.group(1)
            if urlsplit(target).scheme:
                return match.group(0)
            if target.endswith(".md") and not target.startswith("../"):
                return f"]({SITE_URL}{target[:-3]}/)"
            if target.startswith("../"):
                return f"](https://github.com/lab-emi/RustEDA/blob/{git_head(ROOT)}/{target[3:]})"
            return f"]({SITE_URL}{target})"

        sections.append(re.sub(r"\]\(([^ )]+)\)", absolute, source).strip())
    return "\n\n---\n\n".join(sections) + "\n"


def build(stage, site):
    for path in (stage, site):
        if path.exists():
            shutil.rmtree(path)
        path.mkdir(parents=True)
    files = {}
    roots = [(ROOT, ''), (ROOT/'apps', 'workbench')] + [(ROOT/'modules'/name, 'modules/'+name.lower()) for name in MODULES]
    total = 0
    for repo, prefix in roots:
        docs_root = repo/'docs'
        if not docs_root.exists():
            continue
        for src in sorted(docs_root.rglob('*')):
            if not src.is_file() or src.suffix not in SUFFIXES:
                continue
            if src.resolve() in RETIRED_BENCHMARK_ASSETS:
                continue
            rel = src.relative_to(docs_root)
            if any(part.startswith(('.', '_')) for part in rel.parts) or src.name in ('requirements.txt', 'requirements.in'):
                continue
            # Agent handoff prompts and Jinja theme overrides are not standalone site pages.
            if repo == ROOT and rel.parts[0] in ('handoffs', 'overrides'):
                continue
            total += src.stat().st_size
            if len(files) >= MAX_FILES or total > MAX_BYTES:
                raise SystemExit('DOCS_BUDGET: documentation exceeds file or byte cap')
            files[src.resolve()] = stage/prefix/rel
    # The license remains available without exposing local coordination files.
    files[(ROOT/'LICENSE').resolve()] = stage/'license.txt'
    revisions = {repo: git_head(repo) for repo, _ in roots}

    def link(value, source, dest, html=False):
        url = urlsplit(value)
        if url.scheme or url.netloc or not url.path or url.path.startswith('/'):
            return value
        if url.path in ('llms.txt', 'llms-full.txt', 'robots.txt'):
            return value
        target = (source.parent/unquote(url.path)).resolve()
        suffix = ('?'+url.query if url.query else '') + ('#'+url.fragment if url.fragment else '')
        if target in RETIRED_BENCHMARK_ASSETS:
            import os
            output = stage/'benchmarks.md'
            if html:
                output = stage/'benchmarks'
                return Path(os.path.relpath(output, dest.parent)).as_posix()+'/'
            return Path(os.path.relpath(output, dest.parent)).as_posix()

        staged_target = (dest.parent/unquote(url.path)).resolve()
        if not html and staged_target in files.values():
            return value
        if target in files:
            import os
            output = files[target]
            if html and output.suffix == '.md':
                output = output.parent if output.name == 'index.md' else output.with_suffix('')
                return Path(os.path.relpath(output, dest.parent)).as_posix()+'/'+suffix
            return Path(os.path.relpath(output, dest.parent)).as_posix()+suffix
        # Code and benchmark archives stay in their owning repository at its pinned SHA.
        for repo, _ in reversed(roots):
            if target.is_relative_to(repo):
                relative = target.relative_to(repo)
                if not target.exists() and str(relative).startswith(('crates/core/', 'crates/formats/', 'crates/apps/rusteda-cli/')):
                    candidate = ROOT/'modules/RustEDA-Common'/relative
                    if candidate.exists():
                        repo = ROOT/'modules/RustEDA-Common'
                        target = candidate
                        relative = target.relative_to(repo)
                if not target.exists():
                    raise ValueError(f'Broken source link: {source.relative_to(ROOT)} -> {value}')
                name = 'RustEDA' if repo in (ROOT, ROOT/'apps') else repo.name
                if repo == ROOT/'apps':
                    relative = Path('apps')/relative
                kind = 'tree' if target.is_dir() else 'blob'
                return f'https://github.com/lab-emi/{name}/{kind}/{revisions[repo]}/{quote(relative.as_posix())}'+suffix
        raise ValueError(f'Link escapes the source tree: {source} -> {value}')

    for src, dest in files.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        if src.suffix == '.html':
            content = re.sub(r'((?:href|src|srcset)=")([^"\s]+)(")', lambda m: m[1]+link(m[2], src, dest, html=True)+m[3], src.read_text())
            dest.write_text(content)
            continue
        if src.suffix != '.md':
            shutil.copyfile(src, dest)
            continue
        parts = re.split(r'(```.*?```|~~~.*?~~~)', src.read_text(), flags=re.S)
        for i in range(0, len(parts), 2):
            parts[i] = re.sub(r'\]\(([^\s)]+)\)', lambda m: ']('+link(m[1], src, dest)+')', parts[i])
            parts[i] = re.sub(r'((?:href|src|srcset)=")([^"\s]+)(")', lambda m: m[1]+link(m[2], src, dest)+m[3], parts[i])
        dest.write_text(''.join(parts))

    # Emit SEO & AI-retrieval root text artifacts directly into the staged docs root.
    (stage/'robots.txt').write_text(generate_robots_txt())
    (stage/'llms.txt').write_text(generate_llms_txt())
    (stage/'llms-full.txt').write_text(generate_llms_full_txt())

    def prefix_nav(item, prefix):
        if isinstance(item, str):
            return item if '://' in item else prefix+'/'+item
        if isinstance(item, list):
            return [prefix_nav(x, prefix) for x in item]
        return {key: prefix_nav(value, prefix) for key, value in item.items()}

    def prune(item):
        if isinstance(item, str):
            return None if item.endswith('/roadmap.md') else item
        if isinstance(item, list):
            return [p for x in item if (p := prune(x)) is not None]
        result = {key: p for key, value in item.items() if (p := prune(value)) is not None}
        return result or None

    nav = [
        {'Overview': 'index.md'},
        {'Get started': [
            {'Build': 'development.md'},
            {'Run a flow': 'flows.md'},
            {'Mixed-Signal Flow': 'mixed-signal.md'},
            {'PDKs & SRAM': 'pdks.md'},
            {'vs OpenROAD / LibreLane': 'comparisons.md'},
            {'FAQ': 'faq.md'},
        ]},
        {'Workbench': [
            {'Overview': 'workbench/index.md'},
            {'Architecture': 'application-integration.md'},
        ]},
    ]
    module_nav = [{'Overview': 'modules.md'}]
    for name in MODULES:
        repo = ROOT/'modules'/name; prefix = 'modules/'+name.lower()
        source_config = repo/'docs/mkdocs.yml'
        if source_config.exists():
            entries = prune(prefix_nav(yaml.safe_load(source_config.read_text())['nav'], prefix))
        else:
            entries = [{'Overview': prefix+'/index.md'}]
            docs = sorted(p for p in (repo/'docs').rglob('*.md') if p.name != 'index.md')
            groups = {}
            for file in docs:
                rel = file.relative_to(repo/'docs').as_posix()
                title = next((line.lstrip('# ').strip() for line in file.read_text().splitlines() if line.startswith('# ')), rel)
                if rel.startswith('specs/'):
                    section = file.parent.name.replace('-', ' ').title()
                    groups.setdefault('Reference', {}).setdefault(section, []).append({title: prefix+'/'+rel})
                else:
                    group = 'Project' if rel.startswith('brand/') else 'Verification' if rel.startswith('verification/') else 'Interface research' if rel.startswith('research/') else 'Guides'
                    groups.setdefault(group, []).append({title: prefix+'/'+rel})
            for group, pages in groups.items():
                entries.append({group: [{section: contents} for section, contents in pages.items()] if isinstance(pages, dict) else pages})
        module_nav.append({name.replace('-', ' '): entries})
    nav += [
        {'Modules': module_nav},
        {'Evidence': [
            {'Engine progress': 'engine-status.md'},
            {'Reading benchmarks': 'benchmarks.md'},
            {'Archived implementation measurements': 'benchmarks/multi-design.md'},
            {'Historical integration campaign': 'benchmarks/phase10-pure-rust-campaign.md'},
            {'Scope and qualification': 'verification.md'},
        ]},
        {'Project': [
            {'Architecture': 'shared-foundation.md'},
            {'Visual identity': 'brand.md'},
            {'Provenance': 'provenance.md'},
            {'Sources and independence': 'independence-and-sources.md'},
            {'What Changed in Our Numbers': 'errata.md'},
        ]},
    ]
    config = yaml.safe_load((ROOT/'docs/mkdocs.yml').read_text())
    if isinstance(config.get('theme'), dict) and config['theme'].get('custom_dir'):
        config['theme']['custom_dir'] = str((ROOT/'docs'/config['theme']['custom_dir']).resolve())
    config.update(docs_dir=str(stage), site_dir=str(site), nav=nav)
    generated = ROOT/'.work/mkdocs-unified.yml'; generated.write_text(yaml.safe_dump(config, sort_keys=False))
    import sys
    subprocess.run([sys.executable, '-m', 'mkdocs', 'build', '--strict', '-f', str(generated)], check=True, timeout=180)
    print(f'Built {len(files)} source files ({total/1024/1024:.1f} MiB) into {site}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT/'.work/docs-site')
    args = parser.parse_args()
    output = args.output.resolve()
    if not output.is_relative_to(ROOT/'.work'):
        parser.error('output must be inside the ignored .work directory')
    build(ROOT/'.work/docs-source', output)
