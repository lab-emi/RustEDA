"""Hash-pinned R20 recipe import, verification, overlay, and prepare-helper tests."""
from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'integration/ibex_sg13g2_ez130/campaigns/early-20261101/r20_recipe.py'
_SPEC = importlib.util.spec_from_file_location('r20_recipe', TOOL)
assert _SPEC is not None and _SPEC.loader is not None
r20 = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(r20)
RECIPE_DIR = ROOT / 'integration/ibex_sg13g2_ez130'
CONTRACT = RECIPE_DIR / 'contract-r20.json'


class R20RecipeTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)
        self.recipe = self.root / 'recipe'
        self.recipe.mkdir()
        self.contract_pin = r20.pins()['contract']

    def _stage_host(self, payload: bytes) -> Path:
        host_root = self.root / 'host'
        rel = Path(self.contract_pin[2][0]).relative_to(r20.RECORDED_ROOT)
        target = host_root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(payload)
        return host_root

    def test_checkout_contains_all_pinned_r20_files(self) -> None:
        verdict = r20.verify(r20.RECIPE_DIR)
        self.assertEqual(verdict['recipe'], {role: 'match' for role in r20.RECIPE})
        self.assertTrue(verdict['ok'])

    def test_projection_tampering_is_rejected_even_when_both_records_agree(self) -> None:
        altered = []
        for original in r20.FROZEN:
            copy = self.root / original.name
            raw = original.read_bytes()
            copy.write_bytes(raw.replace(self.contract_pin[0].encode(), b'0' * 64))
            altered.append(copy)
        with mock.patch.object(r20, 'FROZEN', altered):
            with self.assertRaisesRegex(SystemExit, 'SHA-256 mismatch'):
                r20.pins()

    def test_contract_matches_frozen_pin(self) -> None:
        self.assertEqual(r20.check('contract', CONTRACT, self.contract_pin), 'match')
        self.assertEqual(
            self.contract_pin[:2],
            ('96d227ad2aa23b9b41d853c836a3e9c6fbfe39ec07c02fc64f343418ddc64282', 5666),
        )

    def test_check_fast_rejects_missing_and_wrong_size(self) -> None:
        self.assertEqual(r20.check('contract', self.recipe / 'absent.json', self.contract_pin), 'missing')
        wrong_size = self.recipe / 'wrong-size.json'
        wrong_size.write_bytes(b'{}')
        self.assertEqual(r20.check('contract', wrong_size, self.contract_pin), 'mismatch')

    def test_import_enforces_exact_pin_and_is_idempotent(self) -> None:
        raw = CONTRACT.read_bytes()
        tampered = raw.replace(b'"native_tap_max_gap_um": 30', b'"native_tap_max_gap_um": 15')
        rejected = r20.import_files(self._stage_host(tampered), self.recipe, ['contract'])
        self.assertTrue(rejected['contract'].startswith('not imported'))
        self.assertFalse((self.recipe / 'contract-r20.json').exists())

        good_host = self._stage_host(raw)
        first = r20.import_files(good_host, self.recipe, ['contract'])
        self.assertTrue(first['contract'].startswith('imported from '))
        second = r20.import_files(good_host, self.recipe, ['contract'])
        self.assertEqual(second['contract'], 'already present')

    def test_import_refuses_to_clobber_mismatched_destination(self) -> None:
        (self.recipe / 'contract-r20.json').write_bytes(b'{"tampered": true}')
        with self.assertRaises(SystemExit):
            r20.import_files(self._stage_host(CONTRACT.read_bytes()), self.recipe, ['contract'])

    def test_verify_manifest_matches_complete_r20_manifest(self) -> None:
        manifest_path = self.root / 'complete-manifest.json'
        manifest_path.write_text(
            json.dumps({'files': {role: r20.identity(RECIPE_DIR / name) for role, name in r20.RECIPE.items()}})
        )
        verdict = r20.verify(RECIPE_DIR, manifest_path)
        self.assertEqual(verdict['manifest'], {role: 'match' for role in r20.RECIPE})
        self.assertTrue(verdict['ok'])

    def test_verify_manifest_enforces_required_r20_roles(self) -> None:
        shutil.copy2(CONTRACT, self.recipe / 'contract-r20.json')
        run16_phys = RECIPE_DIR / 'native-physical.json'
        manifest_path = self.root / 'manifest.json'
        manifest_path.write_text(
            json.dumps({
                'files': {
                    'contract': r20.identity(self.recipe / 'contract-r20.json'),
                    'physical': r20.identity(run16_phys),
                }
            })
        )
        verdict = r20.verify(self.recipe, manifest_path)
        self.assertEqual(
            verdict['manifest'],
            {'contract': 'match', 'physical': 'mismatch', 'routing': 'absent', 'prepare': 'absent'},
        )
        self.assertFalse(verdict['ok'])

    def test_overlay_rewrites_only_verified_roles(self) -> None:
        shutil.copy2(CONTRACT, self.recipe / 'contract-r20.json')
        cfg = {'files': {'contract': {'path': 'stale', 'sha256': '0', 'bytes': 0}}}
        updated = r20.overlay(cfg, self.recipe)
        self.assertEqual(updated['files']['contract']['sha256'], self.contract_pin[0])
        self.assertEqual(updated['files']['contract']['bytes'], self.contract_pin[1])
        with self.assertRaises(SystemExit):
            r20.overlay({'files': {'physical': {'path': 'stale', 'sha256': '0', 'bytes': 0}}}, self.recipe)


class PrepareCompatibilityTests(unittest.TestCase):
    """R20 and run16 preparation helpers validate their own tap/decap templates."""

    def _run_physical(self, helper: Path, physical: Path, routing: Path) -> Path:
        spec = importlib.util.spec_from_file_location('prepare_' + helper.stem, helper)
        assert spec is not None and spec.loader is not None
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        out = root / 'frontend/physical'
        out.mkdir(parents=True)
        (root / 'roots.json').write_text(json.dumps({'clock_root': 'n1'}))
        files = {
            role: {'path': str(p)}
            for role, p in (
                ('physical', physical),
                ('routing', routing),
                ('floorplan', RECIPE_DIR / 'native-floorplan.json'),
            )
        }
        module.physical({'root': root, 'files': files}, SimpleNamespace(roots=str(root / 'roots.json')), out)
        return out

    def test_r20_prepare_accepts_r20_recipe_and_writes_audit(self) -> None:
        out = self._run_physical(
            RECIPE_DIR / 'native_frontend_inputs_r20.py',
            RECIPE_DIR / 'native-physical-r20.json',
            RECIPE_DIR / 'native-routing-r20.json',
        )
        self.assertEqual(json.loads((out / 'routing-writer-audit.json').read_text())['status'], 'passed')

    def test_r20_prepare_rejects_run16_physical(self) -> None:
        with self.assertRaisesRegex(ValueError, 'matched decap/tap template differs'):
            self._run_physical(
                RECIPE_DIR / 'native_frontend_inputs_r20.py',
                RECIPE_DIR / 'native-physical.json',
                RECIPE_DIR / 'native-routing.json',
            )

    def test_run16_prepare_rejects_r20_physical(self) -> None:
        with self.assertRaisesRegex(ValueError, 'matched decap/tap template differs'):
            self._run_physical(
                RECIPE_DIR / 'native_frontend_inputs.py',
                RECIPE_DIR / 'native-physical-r20.json',
                RECIPE_DIR / 'native-routing-r20.json',
            )


if __name__ == '__main__':
    unittest.main()
