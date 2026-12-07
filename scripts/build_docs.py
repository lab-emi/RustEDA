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
    'RustSys',
    'RustSim',
    'RustROAD',
    'RustSRAM',
    'RustSTA',
    'RustRCX',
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
RETIRED_BENCHMARK_ASSETS = frozenset((ROOT / name).resolve() for name in (
    'docs/benchmarks/openc910-sky130.json',
    'modules/RustROAD/docs/evidence/placement-benchmark.json',
    'modules/RustROAD/docs/evidence/placement-benchmark-final.time',
    'modules/RustROAD/docs/evidence/placement-benchmark-v2.time',
    'modules/RustROAD/docs/evidence/scale.json',
    'modules/RustROAD/docs/evidence/scale-stretch.json',
))


def git_head(repo):
    return subprocess.check_output(['git', '-C', str(repo), 'rev-parse', 'HEAD'], text=True).strip()


def generate_robots_txt() -> str:
    return (
        "# RustEDA Documentation Site — Open-Source Pure-Rust RTL-to-GDS Suite\n"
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
    return f"""# RustEDA

> Clean-room, 100% pure-Rust open-source RTL-to-GDS ASIC design and verification suite (Apache-2.0) covering 11 independently versioned submodules plus a zero-Python declarative flow executor (`rusteda flow`) and interactive workbench (`RustEDA Studio`). Closes full multi-design RTL-to-GDS + signoff in **8.85–18.76 s** (**102.5×–137.3× pure-Rust E2E** on Apple M6 12T / **89.7×–115.2×** at 4T vs. frozen 4-vCPU Linux LibreLane 3.0.17 baselines; **3.55×–8.39×** on paired 4-vCPU Linux, up to **4.8×** less peak RAM) across **IHP SG13G2**, **SKY130A**, and **GF180MCU D**, with **36.7×–51.2×** same-host full-chip DRC and **12.7×–14.2×** LVS speedups vs. live KLayout/Magic/Netgen and **0 false negatives** across 9 external referees.

## Key Links

- [Documentation Home]({SITE_URL}): Ecosystem overview, Amdahl's Law stage breakdown, RTL-to-GDS closure flowchart, and all 11 modules.
- [GitHub Repository](https://github.com/lab-emi/RustEDA): Superproject, CLI, flow executor, Studio, and benchmark receipts.
- [Full LLM Technical Digest (`llms-full.txt`)]({SITE_URL}llms-full.txt): Single-file complete Markdown digest of architecture, benchmarks, flow loops, comparisons, and FAQ.
- [RustEDA vs. OpenROAD / LibreLane / Yosys / OpenSTA / Magic / KLayout / Netgen / ngspice]({SITE_URL}comparisons/): Objective tool-by-tool comparison and drop-in migration guide.
- [Frequently Asked Questions]({SITE_URL}faq/): PDKs, Amdahl's Law, standalone usage, verification rigor, AI-agent concurrency, and tapeout scope.
- [Run a Zero-Python Flow]({SITE_URL}flows/): Declarative `rusteda.design.v1` flow, iterative loops, `--verify native` vs `--verify referee`.
- [Benchmarks & Receipts]({SITE_URL}benchmarks/): Full head-to-head campaigns and SHA-256 receipts.
- [Phase 10 Pure-Rust Campaign]({SITE_URL}benchmarks/phase10-pure-rust-campaign/): Zero-Python 3-PDK campaign, `--infer-sram`, `macro-place`, `pdn`, 106k–526k scale, and 9-referee 0-FN parity matrix.
- [Ibex Across Three Open PDKs]({SITE_URL}benchmarks/ibex-three-pdk/): Quiet-host 3-block medians on IHP SG13G2 (`7.95×`), SKY130A (`3.55×`), and GF180MCU D (`1.50×`).
- [Multi-Design 100×+ Campaign & Generalization]({SITE_URL}benchmarks/multi-design/): 2026-12-07 pure-Rust E2E (`102.5×–137.3×` @ M6 12T: `ihp_sha256_core` `8.85 s`, `ihp_picorv32_top` `15.51 s`, `ihp_aes_core` `18.76 s`, `sky130_sha256_core` `11.58 s` with `−8.1%` area & `0/0/0` DRVs; `14/14` PASS + live same-host KLayout/Magic/Netgen/OpenSTA/Yosys confirmation) plus 2026-11-19 paired 4-vCPU Linux baselines (`5.40×–8.39×` IHP / `1.59×` SKY130A).
- [Qualification Scope & Known Limits]({SITE_URL}verification/): Honest boundaries, host disclosures, and archived campaigns.

## All 11 Modular Pure-Rust Submodules

- [RustSys]({SITE_URL}modules/rustsys/): Pure-Rust SV-2017 synthesis (`33.8–47.4×` Ibex, `6.6×` less RAM; `5.46×` faster & `−0.9%` smaller on `ihp_aes_core` vs live Yosys 0.71+ABC; zero `sv2v`), `rustsys lint` (`33/33`), `--infer-sram`, and SAT/IC3 `rustsys lec` (`24/24` vs ABC, `44/44` mutants). Replaces Yosys + ABC + `sv2v` + Verilator lint.
- [RustSim]({SITE_URL}modules/rustsim/): Pure-Rust 4-state Verilog & IEEE 1497 SDF simulator (`1.58–2.41×` vs `iverilog`/`vvp`, `8,257/8,257` cycles × 3 PDKs, `14/14` SDF mutants, `O(1)` streaming VCD → `RustSTA power`). Replaces Icarus Verilog.
- [RustROAD]({SITE_URL}modules/rustroad/): Pure-Rust physical design: auto `macro-place` (`-2%` to `-25.5%` HPWL, `+18–20%` Fmax), multi-VDD `pdn`, placement, CTS, in-memory `resize`, `2.1–5.2 s` full-chip routing (powering `102.5–137.3×` pure-Rust E2E; `7.8×` paired Linux routing), native antenna closure, `4.02×` Metal GPU IR-drop/EM (`1.11e-16 V` diff), `159×` GDSII/LEF export, `rustroad schema`, `106k–526k` scale in `≤ 541 MiB`. Replaces OpenROAD + Magic streamout/LEF.
- [RustSRAM]({SITE_URL}modules/rustsram/): 3-PDK self-sufficient SRAM & register-file compiler (`0` legacy tool calls, `94/94` 1P & `58/58` 2P wins vs IHP prebuilt macros with `0` losses, `8192×32`, `≤ 0.56%` Liberty error, `rustsram schema`/`init-spec`, `--infer-sram`). Replaces OpenRAM / fixed IP.
- [RustSTA]({SITE_URL}modules/ruststa/): Multi-corner static timing (`1.17–3.04 s` 3-corner signoff = `2.0–3.5×/corner` vs OpenSTA 3.2, `≤ 0.27 ps` / `≤ 0.02%` Fmax parity, `13–30%` less RAM), Exact CPPR, generated clocks, PVT×RC matrix, Crosstalk/SI, CCS, VCD/SAIF power, Metal DF64/F32 & CUDA propagation, zero-clone `Arc<TimingLib>`. Replaces OpenSTA.
- [RustRCX]({SITE_URL}modules/rustrcx/): 2.5D/3D parasitic extraction (`18–229×` stdcells vs Magic/KPEX, `41.2 ms` 53k DEF @ 4T, `2.39–5.83 s` full-chip 88k–190k-FET GDS LVS ext, `0.388 s` hier. 30.8k-FET SRAM, built-in Metal-accelerated 3D-FD `2.0×` & 3D-BEM `1.42×`, 2D FVM sheet R, TICER). Replaces OpenRCX / Magic / KPEX / FasterCap.
- [RustSpice]({SITE_URL}modules/rustspice/): Differentiable SPICE (`1.47–11.5×` vs `ngspice-47`, `69/69` wins, `0` losses, `22/22` live 3-PDK OpenVAF OSDI fixtures `≤ 0.089%` at `1.7–6.1×`, `874/874` PASS, `1×` adjoints, `672 GFLOP/s` Apple Metal fused Barrett Ozaki-II FP64 & `1.56M corners/s` Metal DF64 batched DC). Replaces ngspice.
- [RustDRC]({SITE_URL}modules/rustdrc/): Hierarchical + Hilbert halo-tiled 3-PDK GDSII/OASIS DRC & process-order antenna with fused `--suite-out` (`36.7–51.2×` faster same-host full-chip DRC vs KLayout & Magic in `1.66–5.33 s` with `0` vs `0`, `108/108` mutants, `0` FN, `109–229×` antenna, exact-`u64` CPU/Metal density, `.lyrdb` export). Replaces KLayout / Magic DRC.
- [RustLVS]({SITE_URL}modules/rustlvs/): Hierarchical device-level LVS & ERC (`12.7–14.2×` faster same-host full-chip 88k–190k-FET GDS LVS in `2.39–5.83 s` vs KLayout+Netgen, `4.38×` vs Netgen on 12.7k-FET SRAM, `30/30` parity, `60/60` mutants, SKY130 parallel-finger PASS, direct GDS via in-process `RustRCX`, Metal 1-WL large-graph refinement, DBU overlays). Replaces Netgen / KLayout LVS.
- [RustLayout]({SITE_URL}modules/rustlayout/): Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer (`120–400+ FPS` Retina GPU, `69 ms` cold CPU single-frame render, `3.3–12.7×` parse, `0.048 ms` `.rlay` reopen, `20/20` exact-DBU XOR mutants, cached XOR diff, DRC/LVS/IR heatmap overlays). Replaces KLayout Viewer / XOR.
- [RustEDA-Common]({SITE_URL}modules/rusteda-common/): Pinned 5-crate foundation (`rusteda-core`, `rusteda-formats`, `rusteda-workspace`, `rusteda-compute` with Metal/CUDA kernels & 6D `--device auto` scheduler with guaranteed CPU fallback, `rusteda-cli-common` unified 11-tool CLI contract).

## Optional

- [Development & Build Guide]({SITE_URL}development/)
- [PDK & SRAM Setup]({SITE_URL}pdks/)
- [Engine Status]({SITE_URL}engine-status/)
- [RustEDA Studio]({SITE_URL}workbench/)
- [License (Apache-2.0)]({SITE_URL}license.txt)
"""


def generate_llms_full_txt() -> str:
    sections = [
        generate_llms_txt().strip(),
        "\n---\n\n# Full Technical Reference Digest\n",
    ]
    sources = [
        ("Root README (Ecosystem, Amdahl Benchmarks & RTL-to-GDS Flow)", ROOT / "README.md"),
        ("Tool-by-Tool Comparison vs Legacy Open-Source EDA", ROOT / "docs/comparisons.md"),
        ("Frequently Asked Questions", ROOT / "docs/faq.md"),
        ("2026-12-07 100x+ Multi-Design Campaign", ROOT / "docs/benchmarks/multi-design.md"),
        ("Phase 10 Pure-Rust Campaign & 9-Referee Parity", ROOT / "docs/benchmarks/phase10-pure-rust-campaign.md"),
    ]
    for title, path in sources:
        text = path.read_text()
        # Strip leading YAML frontmatter if present
        if text.startswith('---\n'):
            end = text.find('\n---\n', 4)
            if end != -1:
                text = text[end + 5:]
        sections.append(f"\n---\n\n## {title}\n\n{text.strip()}\n")
    return "\n".join(sections)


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
            {'PDKs & SRAM': 'pdks.md'},
            {'vs OpenROAD / LibreLane': 'comparisons.md'},
            {'FAQ': 'faq.md'},
            {'Development snapshot': 'development-snapshot.md'},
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
            {'Benchmarks': 'benchmarks.md'},
            {'Phase 10 pure-Rust campaign': 'benchmarks/phase10-pure-rust-campaign.md'},
            {'Ibex across three open PDKs': 'benchmarks/ibex-three-pdk.md'},
            {'Tight-clock Fmax (three PDKs)': 'benchmarks/tight-clock-fmax.md'},
            {'Multi-design generalization': 'benchmarks/multi-design.md'},
            {'PULPissimo synthesis': 'benchmarks/pulpissimo.md'},
            {'PULPissimo IHP full SoC': 'benchmarks/pulpissimo-ihp.md'},
            {'PULPissimo elaboration': 'benchmarks/pulpissimo-elaboration.md'},
            {'Scope and qualification': 'verification.md'},
        ]},
        {'Project': [
            {'Architecture': 'shared-foundation.md'},
            {'Visual identity': 'brand.md'},
            {'Provenance': 'provenance.md'},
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
