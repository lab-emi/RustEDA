#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Verify brand assets and built local links.

This checks documentation, not EDA correctness. Bounds: 2500 HTML pages,
256 MiB total HTML, 8 MiB per page; pages are processed one at a time.
"""
import hashlib
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import subprocess
from urllib.parse import unquote, urlsplit
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT/'.work/docs-site'


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.images = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == 'img':
            self.images.append(attrs)
        for key in ('href', 'src', 'srcset'):
            if key in attrs:
                self.links.append(attrs[key])


def check_responsive_artwork(readme, slug):
    parser = Links()
    parser.feed(readme)
    for suffix in ('banner.gif', 'wordmark.svg'):
        images = [attrs for attrs in parser.images
                  if urlsplit(attrs.get('src', '')).path.endswith(f'{slug}-{suffix}')]
        assert len(images) == 1, (slug, suffix, 'expected one README image')
        attrs = images[0]
        assert attrs.get('alt', '').strip(), (slug, suffix, 'missing alternative text')
        assert 'height' not in attrs, (slug, suffix, 'fixed height distorts responsive artwork')
        assert attrs.get('width') == ('1200' if suffix == 'banner.gif' else '360'), (slug, suffix, 'unexpected display width')


def check_apple_m6_benchmarks():
    """Verify Apple M6 same-host & Phase 10 benchmark receipts without running EDA."""
    for receipt_name in (
        'docs/benchmarks/apple-m6-same-host-20261207.json',
        'docs/benchmarks/apple-m6-same-host-20261222.json',
    ):
        receipt_path = ROOT / receipt_name
        assert receipt_path.stat().st_size <= 65536, f'{receipt_name} exceeds byte cap'
        receipt = json.loads(receipt_path.read_text())
        assert receipt['schema'] == 'rusteda.apple-m6-same-host-benchmark.v1'
        assert 'Apple M6' in receipt['host']['cpu']
        assert 'macOS' in receipt['host']['os']
        assert receipt['methodology']['threads'] == 12
        assert '0% GPU' in receipt['methodology']['gpu_participation_e2e']
        assert len(receipt['gpu_participation_matrix']) >= 8
        expected = ('ihp_sha256_core', 'ihp_picorv32_top', 'ihp_aes_core', 'sky130_sha256_core')
        assert sorted(receipt['designs']) == sorted(expected)
        for name in expected:
            row = receipt['designs'][name]
            r = row['rusteda']
            o = row['oss_native_m6']
            sp = row['same_host_speedups']
            assert r['gpu_used_pct'] == 0.0 and o['gpu_used_pct'] == 0.0, (receipt_name, name)
            assert r['auto_vs_cpu_gds_sha256_identical'] is True, (receipt_name, name)
            assert r['python_subprocesses'] == 0, (receipt_name, name)
            assert r['manufacturability_ok'] is True and r['manufacturability_passed'] == 14, (receipt_name, name)
            assert r['e2e_wall_s_auto'] > 0 and o['e2e_wall_s'] > 0, (receipt_name, name)
            assert abs(sp['e2e_speedup'] - round(o['e2e_wall_s'] / r['e2e_wall_s_auto'], 2)) <= 0.02, (receipt_name, name)

    p10_path = ROOT/'docs/benchmarks/phase10-pure-rust-campaign.json'
    assert p10_path.stat().st_size <= 131072, 'phase10 receipt exceeds byte cap'
    p10 = json.loads(p10_path.read_text())
    assert p10['schema'] == 'rusteda.phase10-campaign.v1'
    assert 'macOS' in p10['host']['os']

    ems_path = ROOT/'docs/benchmarks/rustems-apple-m6-20261207.json'
    assert ems_path.stat().st_size <= 65536, 'rustems receipt exceeds byte cap'
    ems = json.loads(ems_path.read_text())
    assert ems['schema'] == 'rustems.apple-m6-benchmark.v1'
    assert 'Apple M6' in ems['host']['cpu']
    assert ems['determinism_30pt_ihp_ind_1turn']['bit_exact_1t_4t_12t_cpu'] is True
    assert ems['metal_gpu_dense_lu']['gpu_used'] is True
    assert ems['ihp_28ghz_lna_rsi_signoff']['all_phase5_passed'] is True

    ems_v2_path = ROOT/'docs/benchmarks/rustems-v02-apple-m6-20261208.json'
    assert ems_v2_path.stat().st_size <= 65536, 'rustems v0.2 receipt exceeds byte cap'
    ems_v2 = json.loads(ems_v2_path.read_text())
    assert ems_v2['schema'] == 'rustems.apple-m6-v02-benchmark.v1'
    assert 'Apple M6' in ems_v2['host']['cpu']
    assert all(v['bit_exact_1t_4t_12t_cpu'] is True for v in ems_v2['determinism_1t_4t_12t_cpu'].values())
    assert ems_v2['apple_m6_metal_batched_lu']['gpu_used'] is True
    assert ems_v2['apple_m6_metal_batched_lu']['meets_v2_g3_gate'] is True
    assert ems_v2['large_scale_stratified_pfft']['dense_vs_pfft_3k']['below_1e4'] is True
    assert ems_v2['large_scale_stratified_pfft']['kicad_4l_quad_serdes_bus']['invariants_passed'] is True
    assert ems_v2['phase4_vf_and_sim2real']['hamiltonian_vf_all_passive'] is True
    assert ems_v2['phase4_vf_and_sim2real']['hamiltonian_vf_all_100ns_tran_stable'] is True
    assert ems_v2['phase4_vf_and_sim2real']['sim2real_ihp_vna_calibration']['all_passed'] is True
    assert ems_v2['ihp_28ghz_lna_rsi_signoff']['all_phase5_passed'] is True
    assert ems_v2['kicad_28ghz_bpf_rsi_signoff']['all_passed'] is True

    ms_path = ROOT/'docs/benchmarks/mixed-signal-receipt.json'
    assert ms_path.stat().st_size <= 65536, 'mixed-signal receipt exceeds byte cap'
    ms = json.loads(ms_path.read_text())
    assert ms['schema'] == 'rusteda.v1'
    assert ms['ok'] is True
    assert len(ms['gates']) == 20, len(ms['gates'])
    assert all(
        g.get('gate_pass') is True or g.get('metrics', {}).get('gate_pass') is True
        for g in ms['gates'].values()
    )
    assert len(ms['sar_view_comparison']) == 4
    assert all(v['codes_hit'] == 256 and v['missing_code_count'] == 0 and v['gate_pass'] is True
               for v in ms['sar_view_comparison'])

    retired_markers = ('<!-- open-hardware-benchmark:start -->',
                       '<!-- benchmark-16-core:start -->',
                       '<!-- benchmark-full-matrix:start -->',
                       '<!-- gf180-audit:start -->',
                       '<!-- rustspice-ngspice-benchmark:start -->')
    for repo in (ROOT, ROOT/'modules/RustSys', ROOT/'modules/RustSpice'):
        for path in (repo/'README.md', repo/'docs/index.md'):
            text = path.read_text()
            assert all(marker not in text for marker in retired_markers), path


def main():
    check_apple_m6_benchmarks()
    products = [('RustEDA', ROOT)] + [
        (name, ROOT/'modules'/name)
        for name in (
            'RustSchem', 'RustSys', 'RustSTA', 'RustROAD', 'RustRCX', 'RustEMS', 'RustLayout',
            'RustSRAM', 'RustSpice', 'RustDRC', 'RustLVS', 'RustSim', 'RustEDA-Common',
        )
    ]
    logos = set()
    for name, repo in products:
        slug = name.lower(); assets = repo/'docs/assets'
        logo = (assets/f'{slug}-logo.svg').read_bytes(); logos.add(hashlib.sha256(logo).hexdigest())
        root = ET.fromstring(logo); assert root.attrib['viewBox'] == '0 0 256 256'
        poster = ET.parse(assets/f'{slug}-banner.svg').getroot()
        gif = (assets/f'{slug}-banner.gif').read_bytes()
        # Engine gitlinks retain their own published artwork revisions. The older
        # qualified pins use a 1200x360 canvas; the integrated product uses 1200x400.
        allowed_heights = (400,)
        assert gif[:3] == b'GIF' and int.from_bytes(gif[6:8], 'little') == 1200
        assert int.from_bytes(gif[8:10], 'little') in allowed_heights
        assert len(gif) < 750000, (name, 'banner exceeds byte budget')
        dimensions = (int.from_bytes(gif[6:8], 'little'), int.from_bytes(gif[8:10], 'little'))
        assert poster.attrib['viewBox'] == f'0 0 {dimensions[0]} {dimensions[1]}', (name, 'GIF and static poster ratios differ')
        rm_text = (repo/'README.md').read_text()
        assert 'prefers-reduced-motion: reduce' in rm_text
        check_responsive_artwork(rm_text, slug)
        assert dimensions == (1200, 400), (name, 'expected 3:1 Signal Forge banner')
        assert 'AGENTS.md' in (repo/'.gitignore').read_text().splitlines(), (name, 'missing AGENTS.md in .gitignore')
        tracked = subprocess.check_output(['git', '-C', str(repo), 'ls-files', 'AGENTS.md', 'HANDOFF.md'], text=True)
        assert not tracked, (name, 'private instructions remain tracked')
    assert len(logos) == 14

    # Verify SEO & AI-retrieval root artifacts in built static site
    robots = (SITE/'robots.txt').read_text()
    assert 'Sitemap:' in robots and 'llms.txt' in robots, 'robots.txt missing sitemap/llms references'
    assert (SITE/'llms.txt').stat().st_size > 1000, 'llms.txt missing or truncated'
    assert (SITE/'llms-full.txt').stat().st_size > 10000, 'llms-full.txt missing or truncated'
    assert (SITE/'sitemap.xml').stat().st_size > 500, 'sitemap.xml missing'
    home_html = (SITE/'index.html').read_text()
    assert 'application/ld+json' in home_html and 'SoftwareApplication' in home_html, 'homepage missing SoftwareApplication JSON-LD'
    assert 'og:image' in home_html and 'rusteda-og-card.png' in home_html, 'homepage missing OpenGraph image'
    assert 'FAQPage' in (SITE/'faq/index.html').read_text(), 'FAQ page missing FAQPage JSON-LD'

    html = sorted(SITE.rglob('*.html')); assert 7 <= len(html) <= 2500
    assert sum(p.stat().st_size for p in html) < 256*1024*1024
    errors = []
    for p in html:
        assert p.stat().st_size < 8*1024*1024
        parser = Links(); parser.feed(p.read_text())
        for raw in parser.links:
            url = urlsplit(raw)
            if url.scheme or url.netloc or not url.path: continue
            if url.path.startswith('/RustEDA/'):
                target = SITE/unquote(url.path[len('/RustEDA/'):])
            elif url.path.startswith('/'):
                continue
            else: target = p.parent/unquote(url.path)
            if not target.is_file() and not (target/'index.html').is_file():
                errors.append(f'{p.relative_to(SITE)} -> {raw}')
    assert not errors, '\n'.join(errors[:30])
    print(json.dumps({
        'status': 'passed',
        'html_pages': len(html),
        'brand_families': len(logos),
        'seo_artifacts': ['robots.txt', 'sitemap.xml', 'llms.txt', 'llms-full.txt', 'json-ld', 'og:image'],
        'eda_validation': 'not_run',
    }, indent=2))


if __name__=='__main__':main()
