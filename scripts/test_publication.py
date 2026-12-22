#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Plant publication errors without modifying the checkout or creating test commits."""
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from audit_receipts import DESIGNS, check_comparison, read_inputs
from audit_release import IDENTITY, check_notices, fingerprints, validate_commit
from build_docs import redirects, reviewed
import publish_facts as facts
from release_data import DOMAIN, ROOT, manifest, read
from release_site import audit_site, check_link, privacy


class PublicationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = read_inputs()

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()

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

    def test_unapproved_source(self):
        publication = manifest('publication')
        publication['excluded'].pop()
        with self.assertRaisesRegex(ValueError, 'unclassified'):
            reviewed(publication)

    def test_unapproved_output(self):
        publication = manifest('publication')
        unexpected = 'accidental-dump.json'
        (self.root / unexpected).write_text('{}')
        publication.update(files=[], redirects={}, theme_assets={}, generated=[])
        with self.assertRaisesRegex(ValueError, unexpected):
            audit_site(self.root, publication)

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

    def test_redirect_loop(self):
        config = {'files': [], 'redirects': {'index.html': 'old.html', 'old.html': 'index.html'}}
        with self.assertRaisesRegex(ValueError, 'invalid redirect'):
            redirects(config, self.root)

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
