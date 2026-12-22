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

> Clean-room, 100% pure-Rust open-source RTL-to-GDS, Analog/RF & Mixed-Signal ASIC design and verification suite (Apache-2.0) covering 13 independently versioned submodules (12 engine submodules + `RustEDA-Common`) plus a zero-Python declarative flow executor (`rusteda flow`), lock-step mixed-signal co-simulator (`rusteda-ams`), and interactive workbench (`RustEDA Studio`). Measured **same-host on a single Apple M6 Mac (12 cores, 32 GiB UMA, macOS 27.3 arm64, 0% GPU / 100% pure-Rust CPU)** on 2026-12-22, RustEDA closes full multi-design RTL-to-GDS + signoff in **8.69–18.75 s** (**21.1×–28.9× same-host E2E** / **16.9×–26.4× RTL→GDS** vs. native arm64 `OpenROAD 26Q4` + `Yosys 0.71/ABC` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` deep + `Magic 8.3.703` + `Netgen 1.5.330`, **1.07×–1.59×** less peak RAM, `+15.3%` to `+60.8%` higher SS Fmax, `0/0/0` checked SS DRVs, `14/14` physical manufacturability across all 4 chips / `3/4` strict `flow_ok=true`, `0` Python) and passes **20/20 Mixed-Signal G1–G8 gates** (`RustSchem` v2 + `rusteda-ams` + Tier 0–3 Virtual Abstracts + `RustLayout` custom 3-PDK layout: 8-bit IHP SAR ADC `256/256` exact codes across all 4 views + genuine Liberty NLDM SDF + `29/29` full-chip signoff with `0` P&R re-runs) across **IHP SG13G2**, **SKY130A**, and **GF180MCU D**, with **0 false negatives** across 9 external referees.

## Key Links

- [Documentation Home]({SITE_URL}): Ecosystem overview, same-host Apple M6 Amdahl's Law stage breakdown, RTL-to-GDS closure flowchart, CPU vs. Metal GPU audit, and all 13 submodules.
- [Mixed-Signal Analog + Digital Flow]({SITE_URL}mixed-signal/): End-to-end `RustSchem` v2 + `rusteda-ams` + Tier 0–3 Virtual Abstracts + `RustLayout` custom 3-PDK flow (`20/20` G1–G8 gates PASS, 4-view `256/256` SAR ADC with Liberty NLDM SDF, full-chip `29/29` signoff, `4 fs` crossing, `2.86%` idle / `11.92%` active bridge overhead).
- [GitHub Repository](https://github.com/lab-emi/RustEDA): Superproject, CLI, flow executor, Studio, tracked same-host harness (`scripts/bench_m6_same_host.py`), and Apple M6 benchmark receipts.
- [Full LLM Technical Digest (`llms-full.txt`)]({SITE_URL}llms-full.txt): Single-file complete Markdown digest of architecture, same-host Apple M6 benchmarks, GPU participation audit, flow loops, comparisons, and FAQ.
- [RustEDA vs. OpenROAD / LibreLane / Yosys / OpenSTA / Magic / KLayout / Netgen / ngspice]({SITE_URL}comparisons/): Objective same-host Apple M6 tool-by-tool comparison and drop-in migration guide.
- [Frequently Asked Questions]({SITE_URL}faq/): Same-host benchmarks, CPU vs. Metal GPU participation, PDKs, Amdahl's Law, standalone usage, verification rigor, and AI-agent concurrency.
- [Run a Zero-Python Flow]({SITE_URL}flows/): Declarative `rusteda.design.v1` flow, iterative loops, `--verify native` vs `--verify referee`.
- [Apple M6 Benchmarks & GPU Matrix]({SITE_URL}benchmarks/): Full Apple M6 head-to-head campaigns, explicit CPU vs. Metal GPU table, and SHA-256 receipts.
- [Same-Host Apple M6 Multi-Design Campaign]({SITE_URL}benchmarks/multi-design/): 2026-12-22 same-host M6 12T (**`21.1×–28.9×` E2E, `0% GPU / 100% CPU`**: `ihp_picorv32_top` `15.30 vs 442.66 s` `28.93×`, `ihp_aes_core` `18.75 vs 526.56 s` `28.08×`, `ihp_sha256_core` `8.69 vs 241.52 s` `27.79×`, `sky130_sha256_core` `12.29 vs 259.21 s` `21.09×`; `14/14` physical mfg, `3/4` strict `flow_ok=true`, `picorv32` `LEC004` on uninit `cpuregs`).
- [Phase 10 Pure-Rust Campaign]({SITE_URL}benchmarks/phase10-pure-rust-campaign/): Zero-Python 3-PDK Apple M6 campaign (`0% GPU`), `--infer-sram`, `macro-place`, `pdn`, `106k–526k` scale, and 9-referee 0-FN parity matrix.
- [Qualification Scope & Known Limits]({SITE_URL}verification/): Honest boundaries, same-library QoR trade-offs, and GPU participation disclosures.

## All 13 Modular Pure-Rust Submodules (Apple M6 Native · 2026-12-22 · CPU vs. Metal GPU Labeled)

- [RustSchem]({SITE_URL}modules/rustschem/): Clean-room analog/RF & mixed-signal v2 schematic capture, 78 symbols, Paper & Ink SVG/PDF/4K PNG (`5.28/4.98/10.82 ms` CPU), `1.30 ms` P50 Metal (`767 FPS`) @ 25k devices, Razavi auto-layout (`9.13 ms`), `6.1×–27.7×` vs `qucs-s`, live RTL (`112 ms` sync) & Verilog-A/OSDI (`18.6 ms` cache) import, `RustSpice` (`2.71×` faster directly than `ngspice-47`, `6.42e-15` AC) / `RustEMS` / `rusteda-ams` co-sim, 13-mode plotter (`5,779 FPS` 10M-pt), 4 flagship 28 GHz IHP PAs (`6/6` stages), direct GDS LVS, and xschem/Qucs-S/CDL interop. *CPU for CLI/render/plot/co-sim; Metal GPU for `wgpu` canvas.*
- [RustSys]({SITE_URL}modules/rustsys/): Pure-Rust SV-2017 synthesis (**1.08×–6.61×** vs native Yosys 0.71+ABC in `0.48–0.60 s`; zero `sv2v`), `rustsys lint` (`33/33`, `6.13 ms`), `--infer-sram`, and SAT/IC3 `rustsys lec` (`24/24` vs ABC, `44/44` mutants). *CPU-only (0% GPU) in E2E; opt-in Metal priority-cut map.*
- [RustSim]({SITE_URL}modules/rustsim/): Pure-Rust 4-state Verilog & IEEE 1497 SDF simulator (**1.48×–2.46×** total wall / **1.52×–2.04×** sim-only vs `iverilog`/`vvp`, `8,257/8,257` cycles × 3 PDKs, `14/14` SDF checks, `O(1)` streaming VCD → `RustSTA power`). *CPU-only (0% GPU).*
- [RustROAD]({SITE_URL}modules/rustroad/): Pure-Rust physical design: **12.8×–41.8×** faster route+antenna (`3.07–7.25 s`) vs native OpenROAD 26Q4 (`71.5–263.2 s`), **237×** vs Magic GDS, auto `macro-place` (`-2%` to `-25.5%` HPWL, `+18–20%` Fmax), multi-VDD `pdn`, in-memory `resize`, `106k–526k` scale in `≤ 541 MiB`, and native `wgpu` P&R GUI (`706 / 554 FPS` offscreen synthetic bench @ 100k/526k). *CPU-only (0% GPU) for all PnR & `<250k` IR-drop; Apple M6 Metal GPU CSR-PCG `ir-drop` activates automatically at `≥ 250k`-node PDNs (`1.11e-16 V` diff).*
- [RustSRAM]({SITE_URL}modules/rustsram/): 3-PDK self-sufficient SRAM & register-file compiler (`0` legacy tool calls, `94/94` 1P & `58/58` 2P wins vs IHP prebuilt macros with `0` losses, `8192×32`, `≤ 0.56%` Liberty error, `--infer-sram`). *CPU-only (0% GPU).*
- [RustSTA]({SITE_URL}modules/ruststa/): Multi-corner static timing (**1.73×–2.61×** faster 3-corner signoff `1.09–3.13 s` vs `3× OpenSTA 3.2.0` on identical corners, `≤ 0.30 ps` Phase 10 parity), Exact CPPR, generated clocks, PVT×RC, Crosstalk/SI, CCS, VCD/SAIF power, zero-clone `Arc<TimingLib>`. *CPU-only (0% GPU) in E2E; large resident 722k-node Metal DF64/F32 kernel `8.1 / 5.6 ms` vs `9.2 ms` 12T CPU (CPU faster one-shot).*
- [RustRCX]({SITE_URL}modules/rustrcx/): 2.5D/3D parasitic extraction (**21×–80×** vs Magic & **115×–263×** vs KPEX on stdcells in `5.0–14.3 ms`, `42.5 ms` 53k DEF @ 4T, `0.173 s` hier. device-only / `6.18 s` flat 2.5D+FVM 30.8k-FET SRAM, 2D FVM sheet R, TICER). *CPU-only (0% GPU) for 2.5D DEF/GDS; Apple M6 Metal GPU accelerates large `3d-fd` & `3d-bem` solves.*
- [RustEMS]({SITE_URL}modules/rustems/): Differentiable 2.5D/3D layered-medium EM extraction for RFIC GDSII, 3D bondwires & native KiCad 8/9/10 RF PCBs (**v0.2**: 3D thick-metal PEEC `54.9–308.4 ms` / `1,817 ms` PGS, **806×–7,767×** vs stored 3D AWS Palace Order-2, `+1.23%`–`+3.66%` Q / `-0.46%`–`-0.65%` SRF vs `3d-solid`, conformal RWG-MPIE `0.16°–1.69°` phase through `110 GHz`, stratified 2D `pFFT` scaling to 16-port `12k–14k`-unknown SerDes boards in `9.52 s / 1.02 GiB`, `11/11` algebraic Hamiltonian-passive VF + `100 ns` `.tran`, Sim-to-Real calibration `-75.4%` holdout RMS, **unconstrained 28 GHz IHP SG13G2 LNA RSI** `S21 = 17.09 dB`, `|ΔS21| = 0.106 dB`, `|ΔNF| = 0.058 dB` vs 3D-solid Palace O2 + `ngspice-47`, and **28 GHz native KiCad BPF RSI** `|Δf0| = 0.208 GHz`, `|ΔS21| = 0.034 dB`, `0/0` KiCad `10.0.8` DRC). *CPU-only (0% GPU) for sweeps & `pFFT`; Apple M6 Metal GPU accelerates live batched simdgroup complex LU (`N = 1,536–2,560`, `batch = 8`, **2.52×–3.28×** vs `8T` CPU, `3.40e-14` parity).*
- [RustSpice]({SITE_URL}modules/rustspice/): Differentiable SPICE (**1.85×–10.52×** CPU vs `ngspice-47`, median `2.97×`, `69/69` wins, `0` losses under default `--device auto`, `22/22` live 3-PDK OpenVAF OSDI fixtures `≤ 0.089%` at `1.71×–6.05×`, 1/2-tone `.hb`, `.pss`, load-pull, SOA, `1×` adjoints). *CPU-only (0% GPU) for SPICE/OSDI suite & 100-stage CMOS batches; Apple M6 Metal GPU powers Ozaki-II FP64 DGEMM (**583.7 GFLOP/s**, `1.62×` vs 12T) & DF64 diode batched DC (**1.35M–1.39M corners/s**, `2.29×–2.33×` vs 12T).*
- [RustDRC]({SITE_URL}modules/rustdrc/): Hierarchical + Hilbert halo-tiled 3-PDK GDSII/OASIS DRC & antenna with fused `--suite-out` (**33.4×–44.5×** vs KLayout 0.30 deep & **53.4×** vs Magic 8.3 on identical GDS in `1.53–6.01 s`, `0.396 s` 503k-shape SRAM, `108/108` mutants, `0` FN, `58×–132×` antenna). *CPU-only (0% GPU) in E2E; exact-`u64` sliding-window density also supports Metal GPU.*
- [RustLVS]({SITE_URL}modules/rustlvs/): Hierarchical device-level LVS & ERC (**8.6×–10.7×** full-chip 88k–190k-FET IHP GDS LVS on identical GDS in `2.55–6.38 s` vs official KLayout full LVS, `30/30` parity, `60/60` mutants, bit-index bus pairing, SKY130 parallel-finger PASS). *CPU-only (0% GPU) in E2E; Metal 1-WL accelerates large flat `V ≥ 4096` graphs.*
- [RustLayout]({SITE_URL}modules/rustlayout/): Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer (**272–289 FPS** Metal GPU on `1–2 GiB`, `111.1 FPS` GPU XOR; `1.34×–11.95×` CPU parse, `0.099 ms` `.rlay` reopen, fair 4K CPU render `4.75×–7.08×` exact / `6.07×–12.1×` merged from GDS vs 12T KLayout, `12/12` pixel parity, `20/20` exact-DBU CPU XOR) and editable `.rlayout` custom analog/RF layout workbench (0-DBU XOR `GdsWriter`, 512-step undo, DRC-0/RCX-recovered 3-PDK PCells, non-destructive SDL/ECO, A* router, Tier 2 LEF `abstract-export`, bi-directional `rusteda.focus.v1`). *Metal GPU for interactive/multi-frame rendering; CPU (0% GPU) for CLI `render`, editing, parsing & XOR.*
- [RustEDA-Common]({SITE_URL}modules/rusteda-common/): Pinned 5-crate foundation (`rusteda-core`, `rusteda-formats`, `rusteda-workspace`, `rusteda-compute` with lazy GPU probing, Metal/CUDA kernels & recalibrated 6D `--device auto` scheduler with guaranteed CPU fallback, `rusteda-cli-common` unified CLI contract).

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
        ("Root README (Ecosystem, Same-Host Apple M6 Benchmarks & GPU Audit)", ROOT / "README.md"),
        ("Mixed-Signal Analog + Digital Flow (20/20 Gates)", ROOT / "docs/mixed-signal.md"),
        ("Tool-by-Tool Comparison vs Native Open-Source EDA (Apple M6)", ROOT / "docs/comparisons.md"),
        ("Frequently Asked Questions", ROOT / "docs/faq.md"),
        ("2026-12-22 Same-Host Apple M6 Multi-Design Campaign", ROOT / "docs/benchmarks/multi-design.md"),
        ("Phase 10 Pure-Rust Campaign & 9-Referee Parity (Apple M6)", ROOT / "docs/benchmarks/phase10-pure-rust-campaign.md"),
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
            {'Benchmarks (Apple M6)': 'benchmarks.md'},
            {'Same-host Apple M6 multi-design': 'benchmarks/multi-design.md'},
            {'Phase 10 pure-Rust campaign': 'benchmarks/phase10-pure-rust-campaign.md'},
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
