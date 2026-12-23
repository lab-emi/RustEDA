#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Plant publication errors without modifying the checkout or creating test commits."""
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from bs4 import BeautifulSoup

from audit_receipts import check_drc, check_ems, check_pilot, check_loop, DESIGNS, check_comparison, read_inputs
from audit_release import IDENTITY, check_notices, fingerprints, validate_commit
from build_docs import heading_fragment, omit_unused_assets, redirects, repository_url, reviewed
import check_rc_profiles as rc
import publish_facts as facts
from release_data import DOMAIN, ROOT, manifest, read
import score_candidate as scorer
from release_site import (audit_site, check_community, check_html, check_link, check_nav, check_notes,
                          check_markdown_links, compare_search, privacy)


class PublicationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = read_inputs()

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()

    def test_search_requires_text_at_each_unique_location(self):
        home = {'location': '', 'title': 'RustEDA', 'text': 'First chip'}
        self.assertEqual(compare_search([home], [dict(home, text='<p>First  chip</p>')]), 1)
        for changes in ({'text': ''}, {'location': 'lost/'}, {'title': ' '}):
            with self.assertRaises(ValueError):
                compare_search([home], [dict(home, **changes)])
        with self.assertRaises(ValueError):
            compare_search([home], [home, home])

    def test_theme_exclusions_require_the_reviewed_language_and_asset(self):
        publication = manifest('publication')
        with self.assertRaisesRegex(ValueError, 'search assets'):
            omit_unused_assets(publication, self.root, ['en', 'fr'])
        with self.assertRaisesRegex(ValueError, 'changed unused theme asset'):
            omit_unused_assets(publication, self.root, ['en'])
        publication['unused_theme_assets'] = {'site-notices.txt': 'a' * 64}
        with self.assertRaisesRegex(ValueError, 'unexpected theme exclusion'):
            omit_unused_assets(publication, self.root, ['en'])

    def test_binary_markers_are_private_and_hold_ptx(self):
        from check_binary_assets import inspect
        file = self.root / 'program'
        assets = {'example.ttf': b'font-data', 'batch_newton.ptx': b'gpu-data'}
        build = 'private-build-location'
        for enc in ('utf-8', 'utf-16le', 'utf-16be'):
            file.write_bytes(b'\x01' + build.encode(enc) + b'\0')
            record = inspect(file, [build], assets)
            self.assertTrue(record['flagged'])
            self.assertEqual(record['path_marker_indexes'], [0])
            self.assertNotIn(build, json.dumps(record))
        file.write_bytes(b'\0font-data\0')
        record = inspect(file, [build], assets)
        self.assertEqual(record['whole_assets'], ['example.ttf'])
        self.assertFalse(record['flagged'])
        file.write_bytes(b'\0font-data\0gpu-data\0')
        self.assertTrue(inspect(file, [build], assets)['flagged'])
        file.write_bytes(b'')
        with self.assertRaises(ValueError):
            inspect(file, [build], assets)
        with self.assertRaises(ValueError):
            inspect(self.root / 'missing', [build], assets)

    def test_binary_font_reference_integrity(self):
        import io
        import tarfile
        from check_binary_assets import font_bytes
        archive = self.root / 'fixture.tar.gz'
        body = b'font-data'
        expected = {'font.ttf': sha256(body).hexdigest()}
        for count in (1, 0, 2):
            with tarfile.open(archive, 'w:gz') as stream:
                for i in range(count):
                    info = tarfile.TarInfo(f'fonts/{i}/font.ttf')
                    info.size = len(body)
                    stream.addfile(info, io.BytesIO(body))
            if count == 1:
                self.assertEqual(font_bytes(archive, expected), {'font.ttf': body})
                with self.assertRaises(ValueError):
                    font_bytes(archive, {'font.ttf': '0' * 64})
            else:
                with self.assertRaises(ValueError):
                    font_bytes(archive, expected)

    def test_dependency_supplements_require_actual_text_and_archive(self):
        from collect_notices import SUPPLEMENTS, check_supplements
        rights = manifest('rights')
        records = check_supplements(rights)
        key = next(iter(records))
        with patch('collect_notices.read', return_value=records):
            records[key]['texts'] = ['LICENSES/absent.txt']
            with self.assertRaisesRegex(ValueError, 'missing terms'):
                check_supplements(rights)
            records[key]['archive_sha256'] = '0' * 64
            with self.assertRaisesRegex(ValueError, 'invalid supplement'):
                check_supplements(rights)
        del rights['notices']['.'][SUPPLEMENTS]
        with self.assertRaisesRegex(ValueError, 'notice register'):
            check_supplements(rights)

    def test_package_inventory_requires_every_member_and_safe_paths(self):
        from check_distribution import package_lists, package_paths
        for paths in ('', 'Cargo.toml\nCargo.toml', 'Cargo.toml\n../x', 'Cargo.toml\n/etc/x'):
            with self.assertRaisesRegex(ValueError, 'invalid package'):
                package_paths(paths)
        member = dict(name='example', version='1.0.0', publish=[], license='Apache-2.0', id='one',
                      manifest_path=str(self.root / 'driver' / 'Cargo.toml'))
        data = dict(workspace_members=['one', 'missing'], packages=[member])
        findings = dict(missing_copyright_info=['driver/kernels/example.ptx'],
                        missing_licensing_info=['another/LICENSE'])
        with patch('check_distribution.run', return_value={'exit': 1}):
            with self.assertRaisesRegex(ValueError, 'incomplete package inventory'):
                package_lists(self.root, self.root, data, findings)
        data['workspace_members'] = ['one']
        out = self.root / 'review'
        out.mkdir()

        def fake_list(folder, key, workspace, command):
            self.assertIn('--list', command)
            self.assertIn('--offline', command)
            self.assertEqual(command[-1], 'example@1.0.0')
            (folder / key).write_text('Cargo.toml\nLICENSE\nkernels/example.ptx\n')
            return {'exit': 0}

        with patch('check_distribution.run', side_effect=fake_list):
            result = package_lists(self.root, out, data, findings)
        entry = result['members']['example']
        self.assertEqual(entry['root_notices'], ['LICENSE'])
        self.assertEqual(entry['ptx'], ['kernels/example.ptx'])
        self.assertEqual(entry['reuse_findings'], ['kernels/example.ptx'])

    def test_sweep_rejects_missing_arms_and_promoted_results(self):
        from sweep_evidence import check_attempts, check_continuations, check_sweep
        plan = read(ROOT/'benchmarks/fair/protocol.json')
        original = self.data['clock_sweep']
        mutations = [
            lambda rows: rows.pop(),
            lambda rows: rows[0].update(score=1),
            lambda rows: rows[1].update(sdc_sha256='0'*64),
            lambda rows: rows[0].update(post_route_repair=False),
            lambda rows: rows[1]['coverage'].update(passed=17),
            lambda rows: rows[1].update(ok=True, status='reported'),
            lambda rows: rows[1]['coverage'].update(passed=17, failed_or_blocked=-1, partial=1),
            lambda rows: rows[0]['checks']['lvs'].update(rc=1),
            lambda rows: rows[9]['checks']['lvs'].update(passed=True),
            lambda rows: rows[0]['timing']['ss'].update(wns_ns=0.0),
            lambda rows: rows[0]['timing']['ss'].update(cap_viol=0),
            lambda rows: rows[2].update(status='reported'),
            lambda rows: rows[5].update(status='reported'),
            lambda rows: rows[5].update(timing=rows[0]['timing']),
            lambda rows: rows[27]['cost'].update(wall_s=0.0),
            lambda rows: rows[27].update(status='timeout'),
            lambda rows: rows[27].update(post_route_repair=True),
        ]
        for idx, mutate in enumerate(mutations):
            rows = deepcopy(original['attempts'])
            mutate(rows)
            with self.subTest(case=idx), self.assertRaises(ValueError):
                check_attempts(rows, plan)
        doc = deepcopy(original)
        doc['attempts'][0]['cost']['wall_s'] /= 2
        with self.assertRaisesRegex(ValueError, 'provenance'):
            check_sweep(doc)
        with self.assertRaisesRegex(ValueError, 'checkpoint changed'):
            check_continuations(doc)
        doc = deepcopy(original)
        del doc['continuations']
        with self.assertRaisesRegex(ValueError, 'without a checkpoint'):
            check_continuations(doc)

    def test_reject_incomplete_native_evidence(self):
        def run(modify, code=0):
            r = read(ROOT/'benchmarks/loop/native-example.json')
            steps = {s['step']: s for s in r['steps']}
            modify(r, steps, steps['sta']['evidence']['metrics']['ss']['metrics'])
            m = r['manufacturability']['metrics']
            checks = {k: v['evidence'] for k, v in steps.items() if k in scorer.CHECKS}
            report = dict(ok=True, error=None, schema='rusteda.v1', metrics=m, details=dict(checks=checks))
            return scorer.validate_native(code, r, report, pdk='ihp', disabled=24)
        unchanged = lambda *args: None
        self.assertGreater(run(unchanged), 0)
        for code in (1, -9, False):
            with self.subTest(code=code), self.assertRaises(ValueError):
                run(unchanged, code)
        mutations = [
            lambda r,s,m: r.update(ok=False),
            lambda r,s,m: r.update(status='failed'),
            lambda r,s,m: r.update(lec=False),
            lambda r,s,m: r.update(lint=False),
            lambda r,s,m: r['steps'].pop(1),
            lambda r,s,m: r['steps'].append(s['lvs']),
            lambda r,s,m: r['manufacturability']['metrics'].update(skipped=1, passed=16),
            lambda r,s,m: s['lvs']['evidence'].update(metrics={}),
            lambda r,s,m: s['lec_routed']['evidence']['metrics'].update(status='unknown'),
            lambda r,s,m: s['drc_main']['evidence']['metrics'].update(total_violations=1),
            lambda r,s,m: m.update(drv_status='partial'),
            lambda r,s,m: m.update(unconstrained_endpoints=25),
            lambda r,s,m: m.update(unevaluated_limit_checks=1),
        ]
        for i, change in enumerate(mutations):
            with self.subTest(mutation=i), self.assertRaises(ValueError):
                run(change)
        for status in ('skipped', 'blocked', 'failed', 'partial', 'future'):
            with self.subTest(status=status), self.assertRaises(ValueError):
                run(lambda r,s,m: s['power'].update(status=status))

    def test_no_score_without_trusted_references(self):
        policy = dict(inputs={'counter.sv': '0'*64}, pdk='ihp', disabled=24)
        args = dict(inputs=policy['inputs'], pdk='ihp', disabled=24, policy_hash=scorer.canonical_hash(policy),
                    observed_policy=policy)
        with patch.object(scorer,'read',return_value={}), patch.object(scorer,'validate_native',return_value=42), \
                patch.object(scorer,'inspect_artifacts',return_value='a'*64):
            self.assertEqual(scorer.evaluate(self.root, 0, **args)['status'], 'unverified')
            names = ('geometry', 'antenna', 'connectivity', 'timing')
            ids = {k:dict(binary_sha256='1'*64, pdk_sha256='2'*64, deck_sha256='3'*64) for k in names}
            refs = {k:dict(identity=ids[k], gds_sha256='a'*64, policy_sha256=args['policy_hash'],
                           report_sha256='b'*64, exit_code=0, status='passed', ok=True) for k in names}
            args.update(required_references=ids, trusted_reference=refs)
            self.assertEqual(scorer.evaluate(self.root, 0, **args)['score'], 42)
            for bad in (dict(exit_code=1), dict(ok=False), dict(gds_sha256='f'*64),
                        dict(status='REFEREE_UNAVAILABLE'), dict(report_sha256=None)):
                altered = dict(args, trusted_reference={**refs,'timing':dict(refs['timing'],**bad)})
                self.assertIsNone(scorer.evaluate(self.root, 0, **altered)['score'])
            args['observed_policy'] = dict(policy,disabled=23)
            self.assertEqual(scorer.evaluate(self.root, 0, **args)['status'],'ineligible')

    def test_loop_eligibility_and_sampling(self):
        for mutation in [lambda d: d['attempts'].pop(),
                         lambda d: d['attempts'][0].update(score=0),
                         lambda d: d['attempts'][1]['cost'].update(timed_out=True),
                         lambda d: d['selected'].reverse(),
                         lambda d: next(iter(d['external'].values())).update(gds_sha256='0'*64)]:
            doc = deepcopy(self.data['loop'])
            mutation(doc)
            with self.assertRaises(ValueError):
                check_loop(doc)

    def test_pilot_count_and_evidence(self):
        for mutation in [lambda d: d['trials'].pop(), lambda d: d['combined'].update(assigned=10),
                         lambda d: d['trials'][0]['decisions'][0].update(response='{}'),
                         lambda d: d['combined'].update(wilson95=[0,1])]:
            doc = deepcopy(self.data['pilot'])
            mutation(doc)
            with self.assertRaises(ValueError):
                check_pilot(doc)

    def test_contract_files_and_receipt_scope(self):
        import json
        from contract_schemas import outputs
        from jsonschema import Draft202012Validator
        files = outputs()
        self.assertEqual(len(files), 34)
        for file, text in files.items():
            self.assertEqual(file.read_text(), text)
        defs = json.loads(files[ROOT/'docs/contracts/rusteda.v1.schema.json'])['$defs']
        check = Draft202012Validator(defs['receipt'])
        receipt = read(ROOT/'benchmarks/loop/native-example.json')
        partial = read(ROOT/'benchmarks/loop/skipped-example.json')
        self.assertTrue(check.is_valid(receipt) and check.is_valid(partial))
        self.assertFalse(partial['ok'])
        receipt.pop('steps')
        self.assertFalse(check.is_valid(receipt))
        design = Draft202012Validator(json.loads(files[ROOT/'docs/contracts/rusteda.design.v1.schema.json']))
        conf = read(ROOT/'examples/first-chip/sky130.design.json')
        self.assertTrue(design.is_valid(conf))
        conf.pop('sdc',None)
        conf.pop('clock_port',None)
        self.assertFalse(design.is_valid(conf))
        ports = Draft202012Validator(json.loads(files[ROOT/'docs/contracts/rustems.ports.v1.schema.json']))
        for file in (ROOT/'modules/RustEMS/examples').rglob('*.ports.json'):
            self.assertTrue(ports.is_valid(read(file)), file.name)

    def test_bad_number(self):
        with patch.object(facts, 'ROOT', self.root):
            page = self.root / 'index.md'
            block = facts.render_blocks(manifest('claims'), self.data)['summary']
            with patch.object(facts, 'outputs', return_value={page: block}):
                page.write_text(block)
                self.assertEqual(facts.publish(True), 1)
                page.write_text(block.replace('3 of 4 designs', '4 of 4 designs'))
                with self.assertRaisesRegex(ValueError, 'stale derived content'):
                    facts.publish(True)

    def test_full_drc_replay(self):
        config = manifest('claims')
        config['metrics']['p21_standard']['source'] = 'p21_maximal'
        with self.assertRaisesRegex(ValueError, 'incomplete replay table'):
            facts.render_blocks(config, self.data)
        data = deepcopy(self.data)
        rows = data['p21_standard']['rows']
        rows[1] = rows[0]
        with self.assertRaisesRegex(ValueError, 'missing P2.1 case'):
            check_drc(data)
        data = deepcopy(self.data)
        match = data['p21_maximal']['rows'][0]['matched']
        match['status'] = not match['status']
        with self.assertRaisesRegex(ValueError, 'wrong replay match status'):
            check_drc(data)
        data = deepcopy(self.data)
        data['p21_standard']['rows'][0]['stop'] = 'timeout'
        with self.assertRaisesRegex(ValueError, 'unverified markers'):
            check_drc(data)

    def test_replay_needs_complete_measurements(self):
        data = deepcopy(self.data)
        data['drc_standard']['rows'].pop()
        with self.assertRaisesRegex(ValueError, 'missing case'):
            check_drc(data)
        data = deepcopy(self.data)
        data['drc_maximal']['rows'][0]['violations_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'marker mismatch'):
            check_drc(data)
        em = data['ems_live']
        next(iter(em['live']['afs_201pt_aaa'].values()))['under_budget'] = True
        with self.assertRaisesRegex(ValueError, 'budget'):
            check_ems(em)
        em['source_modified'] = True
        with self.assertRaisesRegex(ValueError, 'provenance'):
            check_ems(em)

    def test_removed_drawback(self):
        config = manifest('claims')
        config['templates']['RustROAD'] = config['templates']['RustROAD'].replace('{vias}', 'unknown')
        with self.assertRaisesRegex(ValueError, 'missing disclosure'):
            facts.render_blocks(config, self.data)

    def test_wrong_denominators(self):
        for metric, field, wrong in [('area', 'denominator', '/designs/*/rusteda/non_filler_area_um2'),
                                     ('sram1_total', 'pointer', '/better')]:
            config = manifest('claims')
            config['metrics'][metric][field] = wrong
            with self.subTest(metric=metric), self.assertRaisesRegex(ValueError, 'reference|denominator'):
                facts.render_blocks(config, self.data)

    def test_incomplete_measurement(self):
        for error in ('estimate', 'status', 'ratio', 'sum'):
            data = deepcopy(self.data['dec22'])
            row = data['designs'][DESIGNS[0]]
            r = row['rusteda']
            if error == 'estimate':
                next(iter(r['opensta_3_2_0'].values()))['fmax_mhz'] += 1
            if error == 'status':
                r['flow_ok'] = int(r['flow_ok'])
            if error == 'ratio':
                row['same_host_speedups']['e2e_speedup'] = 1
            if error == 'sum':
                r['rtl_to_gds_wall_s'] += 2
            with self.subTest(error=error), self.assertRaises(ValueError):
                check_comparison(data)

    def test_missing_license(self):
        files = manifest('rights')['notices']['modules/RustSys']
        isc = 'LICENSES/ISC.txt'
        with self.assertRaisesRegex(ValueError, 'missing or modified'):
            fingerprints({isc: files.pop(isc)}, self.root)
        with self.assertRaisesRegex(ValueError, 'SERV licensing'):
            check_notices(ROOT / 'modules/RustSys', files)
        for path in ('LICENSES/SHL-0.51.txt', 'third-party/picorv32/LICENSE', 'third-party/MPL-2.0/LICENSE'):
            root_files = manifest('rights')['notices']['.']
            root_files.pop(path)
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, 'hardware or dependency'):
                check_notices(ROOT, root_files)
        studio = manifest('rights')['notices']['apps']
        studio.pop('third-party/MPL-2.0/LICENSE')
        with self.assertRaisesRegex(ValueError, 'Studio source access'):
            check_notices(ROOT / 'apps', studio)

    def test_notice_text_must_reach_each_export(self):
        projects = manifest('rights')['notices']
        for module in ('RustSys', 'RustSTA', 'RustRCX', 'RustSRAM'):
            name = 'modules/' + module
            projects[name].pop('docs/_tools/site-notices.txt')
            with self.subTest(module=module), self.assertRaisesRegex(ValueError, 'website notices'):
                check_notices(ROOT / name, projects[name])
        publication = manifest('publication')
        publication['files'] = [f for f in publication['files'] if f['destination'] != 'notice.txt']
        with patch('audit_release.manifest', return_value=publication), self.assertRaisesRegex(
                ValueError, 'website notices not delivered'):
            check_notices(ROOT, projects['.'])

    def test_unapproved_source(self):
        publication = manifest('publication')
        publication['excluded'].pop()
        with self.assertRaisesRegex(ValueError, 'unclassified'):
            reviewed(publication)

    def test_nav_identity(self):
        publication = manifest('publication')
        self.assertEqual(check_nav(publication), 64)
        first = publication['nav'][0]['Start']
        first[-1]['FAQ'] = 'index.md'
        with self.assertRaisesRegex(ValueError, 'duplicate page'):
            check_nav(publication)

    def test_source_links_preserve_github_anchors(self):
        repo = ROOT / 'modules/RustSchem'
        file = repo / 'docs/simulators.md'
        link = repository_url(file, {repo: 'main'}, 'chained-em-spice-adjoint')
        self.assertTrue(link.endswith('#chained-em--spice-adjoint'))
        check_link('index.html', link, set(), {})
        with self.assertRaisesRegex(ValueError, 'missing source anchor'):
            check_link('index.html', link.replace('--spice', '-spice'), set(), {})

    def test_checkout_and_site_use_the_same_heading(self):
        doc = ROOT / 'modules/RustSchem/docs/cli-and-agents.md'
        git_id = 'optimistic-concurrency---base-rev'
        site_id = 'optimistic-concurrency-base-rev'
        self.assertEqual(heading_fragment(doc, git_id, site=True), site_id)
        self.assertEqual(heading_fragment(doc, site_id, site=False), git_id)
        self.assertEqual(heading_fragment(doc, 'manual-id', site=True), 'manual-id')
        with self.assertRaisesRegex(ValueError, 'dead anchor'):
            check_markdown_links(doc.parent / 'GUIDE.md', doc.parent, f'[Sheet]({doc.name}#{site_id})')

    def test_unapproved_output(self):
        publication = manifest('publication')
        unexpected = 'accidental-dump.json'
        (self.root / unexpected).write_text('{}')
        publication.update(files=[f for f in publication['files'] if f['source'] == 'CITATION.cff'],
                           redirects={}, theme_assets={}, generated=[])
        (self.root / 'CITATION.cff').write_bytes((ROOT / 'CITATION.cff').read_bytes())
        with self.assertRaisesRegex(ValueError, unexpected):
            audit_site(self.root, publication)

    def test_missing_community_documents(self):
        publication = manifest('publication')
        publication['files'] = [f for f in publication['files'] if f['source'] != 'CITATION.cff']
        with self.assertRaisesRegex(ValueError, 'missing citation'):
            check_community(publication)
        for name in ('SECURITY.md', 'RELEASING.md'):
            damaged = deepcopy(publication)
            del damaged['community'][name]
            with self.assertRaisesRegex(ValueError, 'community guide set'):
                check_community(damaged)

    def test_path_leaks(self):
        privacy('project/test.v', 'example')
        for path in ('/' + 'Users/person/work', '%252Fhome%252Fperson', r'C:\\Users\\person',
                     r'\u002fprivate\u002ftmp\u002fexport', 'file:' + '///secrets'):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, 'local path'):
                privacy(path, 'example')

    def test_broken_links(self):
        targets = {'index.html': {'start'}}
        check_link('index.html', DOMAIN + '#start', targets, targets)
        for link in ['missing/', '#unknown', DOMAIN + 'removed.html', 'javascript:void(0)']:
            with self.subTest(link=link), self.assertRaises(ValueError):
                check_link('index.html', link, targets, targets)

    def test_nested_readme_links(self):
        repo = self.root / 'repo'
        path = repo / 'guide/README.md'
        path.parent.mkdir(parents=True)
        (repo / 'index.md').write_text('# Run 16\n')
        body = f'[Record](../index.md#run-16) [Site]({DOMAIN}evidence/)'
        path.write_text(body)
        self.assertEqual(check_markdown_links(path, repo, body), [('index.html', DOMAIN + 'evidence/')])
        for bad in ['../missing.json', '../index.md#retired', '../index.md#ret%69red', '../../']:
            with self.subTest(link=bad), self.assertRaisesRegex(ValueError, 'dead (link|anchor)'):
                check_markdown_links(path, repo, f'[Record]({bad})')

    def test_redirect_loop(self):
        config = {'files': [], 'redirects': {'index.html': 'old.html#old', 'old.html': 'index.html#new'}}
        with self.assertRaisesRegex(ValueError, 'invalid redirect'):
            redirects(config, self.root)

    def test_rc_inputs_and_archives_are_pinned(self):
        record = manifest('rights')['rc_profiles']
        groups = rc.inventory(record)
        self.assertEqual(sum(map(len, groups.values())), 10)
        key, entry = next(iter(record['assets'].items()))
        entry['url'] += '.other'
        with self.assertRaisesRegex(ValueError, 'RC archive identity'):
            rc.inventory(record)
        file = self.root / 'archive'
        file.write_bytes(b'wrong')
        with self.assertRaisesRegex(ValueError, 'RC archive checksum'):
            rc.materialize(file, dict(entry, bytes=5), groups[key], self.root)

    def test_rc_profile_relocation_cannot_change_coefficients_or_inputs(self):
        original = rc.RCX / 'fixtures/pdk/sky130-rc-nom.json'
        profile = read(original)
        for source in profile['sources']:
            suffix = source['path'].split('/' + profile['pdk_version'] + '/')[1]
            source['path'] = str(self.root / 'sky130/versions' / profile['pdk_version'] / suffix)
        rebuilt = self.root / 'rebuilt.json'
        rebuilt.write_text(json.dumps(profile))
        rc.compare(original, rebuilt, self.root)
        for changed in ('path', 'digest', 'coefficient'):
            data = deepcopy(profile)
            if changed == 'path':
                data['sources'][0]['path'] += '.other'
            elif changed == 'digest':
                data['sources'][0]['sha256'] = '0' * 64
            else:
                data['layers'][0]['area_cap_pf_per_um2'] += 1
            rebuilt.write_text(json.dumps(data))
            with self.assertRaises(ValueError):
                rc.compare(original, rebuilt, self.root)

    def test_retired_urls(self):
        # Sorted routes in the pre-redesign export, minus pages that kept their URL.
        names = sorted(manifest('publication')['redirects'])
        self.assertEqual(len(names), 245)
        self.assertEqual(sha256('\n'.join(names).encode()).hexdigest(),
                         '4d303fc6af06513b49c9e0b7fd08b7eedd900e4684101cc2282a42923d4c37c5')

    def test_redirect_needs_the_reviewed_fragment_in_both_links(self):
        old = 'retired/index.html'
        config = {'files': [{'kind': 'page', 'url': 'archive/index.html'}],
                  'redirects': {old: 'archive/index.html'}}
        with self.assertRaisesRegex(ValueError, 'invalid redirect'):
            redirects(config, self.root)
        config['redirects'][old] += '#note-source'
        redirects(config, self.root)
        page = (self.root / old).read_text()
        check_html(old, page, {}, [], {}, config)
        for damaged in (page.replace('#note-source', '', 1), page.replace('#note-source', '#other')):
            with self.assertRaisesRegex(ValueError, 'invalid redirect'):
                check_html(old, damaged, {}, [], {}, config)

    def test_archive_rejects_missing_swapped_and_stale_sources(self):
        revision = 'a' * 40
        prefix = f'https://github.com/lab-emi/RustEDA/blob/{revision}/apps/docs/'
        article = BeautifulSoup(f'<a id="note-one" href="{prefix}brand/README.md">Brand</a>'
                                f'<a id="note-two" href="{prefix}page.html">Page</a>', 'html.parser')
        routes = {'workbench/brand/index.html': 'archive/index.html#note-one',
                  'workbench/page.html': 'archive/index.html#note-two'}
        with patch('release_site.git', return_value=revision):
            check_notes(article, routes)
            for damaged in ({}, dict(zip(routes, reversed(routes.values())))):
                with self.assertRaises(ValueError):
                    check_notes(article, damaged)
        with patch('release_site.git', return_value='b' * 40):
            with self.assertRaisesRegex(ValueError, 'unpinned'):
                check_notes(article, routes)

    def test_bad_metadata(self):
        signed = 'Signed-off-by: ' + IDENTITY
        header = f'{IDENTITY}\n{IDENTITY}\ndocs: fix links\n\n'
        validate_commit('fixture', header + signed, [signed])
        for extra in ['Co-authored-by: Claude <example@example.invalid>', 'Reviewed-by: Anthropic',
                      'Co-authored-by: A Person <a@example.invalid>', signed]:
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                validate_commit('fixture', header + signed + '\n' + extra, [signed, extra])
        with self.assertRaises(ValueError):
            validate_commit('fixture', header, [])

    def test_ambiguous_json(self):
        source = self.root / 'claims.json'
        for invalid in ('{"a": 42, "a": 1}', '[NaN]', '[1e512]'):
            source.write_text(invalid)
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                read(source)

    def test_tampered_asset(self):
        publication = manifest('publication')
        publication['files'][0]['sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'input changed'):
            reviewed(publication)


if __name__ == '__main__':
    unittest.main()
