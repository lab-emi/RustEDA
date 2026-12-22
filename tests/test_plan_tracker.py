"""Verify plan receipts with the pinned evidence and disposable local fixtures."""

from contextlib import redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

from scripts import plan_tracker as tracker
from scripts import project_historical_baselines as historical


class BaselineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.baseline = tracker.load_baselines(tracker.ROOT)

    def test_receipt_pins_are_verified(self):
        sources = self.baseline["sources"]
        self.assertEqual(set(tracker.BASELINE_RECEIPTS), {"ihp", "sky130", "tight_clock", "multi_design", "paired_qor"})
        campaign = json.loads((tracker.ROOT / "docs/benchmarks/phase10-pure-rust-campaign.json").read_bytes())
        locked = campaign["librelane_openroad_live_comparison"]["locked_baseline_receipts"]
        self.assertEqual(len(locked), 5)
        for name, (_, pinned, _) in tracker.BASELINE_RECEIPTS.items():
            with self.subTest(receipt=name):
                source = sources[name]
                original = source["original"]
                self.assertEqual(original["sha256"], pinned)
                self.assertEqual({k: original[k] for k in ("bytes", "sha256")}, locked[original["path"]])
                self.assertEqual(tracker.fingerprint(tracker.ROOT / source["path"])["sha256"], source["sha256"])
                self.assertNotEqual(source["sha256"], pinned)
                self.assertEqual(source["live_comparison"], "unverified")
                self.assertEqual(sources[name]["status"], "verified")

    def test_ihp_keeps_foundry_schedule_and_source_comparison_verdict(self):
        ihp = self.baseline["ibex"]["ihp-sg13g2"]
        native = ihp["flows"]["rusteda"]
        self.assertEqual(native["wall_seconds"], 717.301)
        self.assertEqual(native["end_to_end_seconds"], 751.54)
        self.assertEqual(native["peak_rss_kib"], 2254980)
        self.assertEqual(native["qor"]["vias"], 120585)
        self.assertEqual(native["external_tool_seconds"]["lvs"], 120.418)
        self.assertEqual(ihp["foundry_check_schedule"]["serial_sum_seconds"], 663.34)
        self.assertIsNone(ihp["comparison_eligibility"]["end_to_end_speedup"])

    def test_sky130_keeps_gds_and_full_signoff_endpoints_separate(self):
        sky = self.baseline["ibex"]["sky130A"]
        native = sky["flows"]["rusteda"]
        reference = sky["flows"]["librelane"]
        self.assertEqual(native["wall_seconds"], 499.64)
        self.assertEqual(native["peak_rss_kib"], 642000)
        self.assertEqual(native["median_cgroup_peak_bytes"], 4294967296)
        self.assertEqual(native["ss_fmax_mhz"], 23.819)
        self.assertEqual(native["verdicts"]["antenna"], "failed")
        self.assertIsNone(native["end_to_end_seconds"])
        self.assertIsNone(reference["peak_rss_kib"])
        self.assertIsNone(native["external_tool_seconds"])

    def test_gf180_keeps_producer_pair_layout_and_fill_samples_separate(self):
        gf180 = self.baseline["ibex"]["gf180mcuD"]
        native = gf180["flows"]["rusteda"]
        self.assertEqual(native["wall_seconds"], 474.42)
        self.assertEqual(native["cgroup_peak_bytes"], 2237145088)
        self.assertIsNone(native["peak_rss_kib"])
        self.assertEqual(native["verdicts"]["drc"], "failed")
        self.assertEqual(gf180["native_layout"]["producer_wall_seconds"], 452.82)
        self.assertEqual(gf180["native_layout"]["qor"]["drc"]["gating_rules"]["M4.4"], 1)
        self.assertEqual(gf180["floating_fill_seconds"], 62.458)

    def test_tight_clock_and_multi_design_include_both_arms(self):
        runs = self.baseline["tight_clock"]["runs"]
        self.assertEqual(runs["sky130-rusteda-40ns-delay"]["ss_fmax_mhz"], 31.927)
        self.assertEqual(runs["sky130-rusteda-40ns-delay"]["peak_rss_kib"], 700160)
        self.assertEqual(runs["ihp-librelane-20ns-delay4"]["target_period_ns"], 20)
        self.assertAlmostEqual(runs["gf180-librelane-65ns-delay4-d60"]["ss_fmax_mhz"], 16.5765, places=4)
        targets = self.baseline["multi_design"]["targets"]
        self.assertEqual(set(targets), {"ihp_picorv32_top", "ihp_aes_core", "ihp_sha256_core", "sky130_sha256_core"})
        pico = targets["ihp_picorv32_top"]
        self.assertEqual(pico["flows"]["rusteda"]["ss_fmax_mhz"], 46.0336)
        self.assertEqual(pico["flows"]["rusteda"]["signoff_wall_seconds"], 344.128)
        self.assertEqual(pico["flows"]["librelane"]["verdicts"]["logic"], "unverified")
        self.assertAlmostEqual(pico["producer_speedup"], 1447.544 / 172.589, places=6)

    def test_paired_qor_keeps_both_arms_for_all_three_processes(self):
        pairs = self.baseline["paired_qor"]["pairs"]
        self.assertEqual(set(pairs), {"IHP SG13G2", "SKY130A", "GF180MCU D"})
        for pair in pairs.values():
            self.assertEqual(set(pair["flows"]), {"RustEDA", "LibreLane"})
        self.assertEqual(pairs["IHP SG13G2"]["flows"]["RustEDA"]["standard_cell_area_um2"], 187585.1712)

    def test_tampered_historical_blob_rejected_before_extraction(self):
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            historical.project("paired_qor", b"modified bytes", {})

    def test_hash_mismatch_is_rejected_before_parsing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / tracker.PROJECTION_DIR / "ihp.json"
            path.parent.mkdir(parents=True)
            path.write_bytes(b"modified bytes")
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                tracker.load_baselines(root)

    def test_missing_supplement_does_not_invalidate_required_receipts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in tracker.BASELINE_RECEIPTS:
                path = tracker.PROJECTION_DIR / f"{name}.json"
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).symlink_to(tracker.ROOT / path)
            baseline = tracker.load_baselines(root)
        self.assertEqual(baseline["sources"]["gf180_layout"]["status"], "unverified")
        self.assertEqual(baseline["ibex"]["gf180mcuD"]["flows"], {})


class EnvironmentTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.bin = self.root / "bin"
        self.bin.mkdir()

    def file(self, path, data):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return hashlib.sha256(data).hexdigest()

    def make_pdk(self, name, path):
        library = tracker.PDKS[name][1]
        files = {
            f"libs.ref/{library}/lib/tt.lib": b"liberty",
            f"libs.ref/{library}/lef/cells.lef": b"lef",
            "libs.tech/klayout/tech/drc/rules/main.drc": b"drc",
        }
        return {relative: self.file(path / relative, data) for relative, data in files.items()}

    def test_snapshot_schema_digests_and_git_with_missing_tools(self):
        binary = self.bin / "opensta-real"
        digest = self.file(binary, b"#!/bin/sh\nprintf '3.2.0\\n' >&2\n")
        binary.chmod(0o755)
        (self.bin / "sta").symlink_to(binary)
        pdk_paths = {
            "ihp-sg13g2": self.root / "pdks/ihp-open-pdk/current/root/ihp-sg13g2",
            "sky130A": self.root / "sky-install/sky130A",
            "gf180mcuD": self.root / "gf-install",
        }
        digests = {name: self.make_pdk(name, path) for name, path in pdk_paths.items()}
        status = {"ok": False, "modules": [
            {"path": "apps", "head": "a" * 40, "state": "pinned"},
            {"path": "modules/RustROAD", "head": "b" * 40, "state": "dirty"},
            {"path": "modules/RustSTA", "head": None, "state": "uninitialized"},
        ]}
        (self.root / "dev").write_text(f"print({json.dumps(json.dumps(status))})\nraise SystemExit(1)\n",
                                      encoding="utf-8")
        environment = {"PATH": str(self.bin), "HOME": str(self.root),
                       "RUSTEDA_SKY130_ROOT": str(pdk_paths["sky130A"].parent),
                       "RUSTEDA_GF180_ROOT": str(pdk_paths["gf180mcuD"])}
        with mock.patch.dict(os.environ, environment, clear=True):
            receipt = tracker.env_snapshot(self.root)

        self.assertEqual(receipt["schema"], "rusteda.plan-env-snapshot.v1")
        self.assertTrue(receipt["host"]["arch"])
        self.assertTrue(receipt["host"]["os"])
        self.assertGreater(receipt["host"]["cpu_count"], 0)
        self.assertGreater(receipt["host"]["ram_bytes"], 0)
        self.assertEqual(set(receipt["tools"]), set(tracker.TOOL_PROBES))
        sta = receipt["tools"]["opensta"]
        self.assertEqual((sta["status"], sta["version"], sta["path"], sta["sha256"]),
                         ("available", "3.2.0", str(binary), digest))
        self.assertEqual(receipt["tools"]["openroad"],
                         {"status": "missing", "path": None, "version": None, "sha256": None})
        for name, path in pdk_paths.items():
            pdk = receipt["pdks"][name]
            self.assertEqual(pdk["status"], "available")
            files = {path: facts["sha256"] for items in pdk["roots"][str(path)].values()
                     for path, facts in items.items()}
            self.assertEqual(files, digests[name])
        self.assertEqual(receipt["git"]["head"], "a" * 40)
        self.assertFalse(receipt["git"]["dev_status_ok"])
        self.assertEqual(receipt["git"]["submodules"]["modules/RustROAD"]["head"], "b" * 40)
        self.assertIsNone(receipt["git"]["submodules"]["modules/RustSTA"]["head"])

    def test_explicit_missing_pdk_root_does_not_fall_back(self):
        self.make_pdk("sky130A", self.root / "sky130A")
        with mock.patch.dict(os.environ, RUSTEDA_SKY130_ROOT=str(self.root / "not-installed")):
            pdk = tracker.pdk_snapshot("sky130A", self.root)
        self.assertEqual(pdk["status"], "missing")


class PhaseTests(unittest.TestCase):
    def test_missing_oracles_leave_gates_and_targets_unverified(self):
        with mock.patch.object(tracker, "find_tool", return_value=None), \
                mock.patch.object(tracker, "pdk_roots", return_value=[]):
            receipt = tracker.phase_receipt(tracker.ROOT, 3)
        self.assertEqual(receipt["status"], "unverified")
        self.assertEqual(receipt["gates"]["baseline_lock"]["status"], "passed")
        psm = receipt["gates"]["openroad_psm_parity"]
        self.assertEqual(psm["status"], "unverified")
        self.assertEqual(psm["missing_oracles"], ["openroad"])
        self.assertEqual(set(psm["missing_pdks"]), set(tracker.PDKS))
        fmax = receipt["victory_targets"]["tight_clock_fmax"]
        self.assertEqual(fmax["status"], "unverified")
        sky = fmax["metrics"]["sky130_ss_fmax_mhz"]
        self.assertEqual((sky["operator"], sky["target"], sky["baseline"]), (">=", 32, 31.927))
        self.assertAlmostEqual(sky["baseline_minus_reference"], 5.863)
        self.assertAlmostEqual(sky["baseline_minus_target"], -0.073)
        self.assertIsNone(sky["current"])

    def test_phase_zero_runs_the_three_repository_checks_with_requested_limits(self):
        with mock.patch.object(tracker, "find_tool", return_value=None), \
                mock.patch.object(tracker, "pdk_roots", return_value=[]), \
                mock.patch.object(tracker, "run_check", return_value={"status": "passed", "reason": None}) as check:
            receipt = tracker.phase_receipt(tracker.ROOT, 0, run_checks=True, memory_mib=512, timeout=35)
        check.assert_has_calls([
            mock.call((sys.executable, "./dev", "doctor", "--json"), tracker.ROOT, 512, 35),
            mock.call((sys.executable, "./dev", "shared", "--json"), tracker.ROOT, 512, 35),
            mock.call((sys.executable, "scripts/check_repository_boundaries.py"), tracker.ROOT, 512, 35),
        ])
        self.assertEqual(check.call_count, 3)
        self.assertEqual(receipt["status"], "passed")
        self.assertEqual(receipt["victory_targets"]["ir_drop_and_em"]["status"], "unverified")

    def test_measured_check_records_exit_code_rss_and_bounded_output(self):
        code = ("import sys; print('x' * 100000 + 'stdout-end'); "
                "print('stderr-end', file=sys.stderr); sys.exit(7)")
        result = tracker.run_check((sys.executable, "-c", code), tracker.ROOT, 4096, 10)
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["exit_code"], 7)
        self.assertGreater(result["peak_rss_kib"], 0)
        self.assertGreater(result["wall_seconds"], 0)
        self.assertLessEqual(len(result["stdout_tail"]), tracker.TAIL_BYTES)
        self.assertTrue(result["stdout_tail"].endswith("stdout-end\n"))
        self.assertEqual(result["stderr_tail"], "stderr-end\n")

    def test_timeout_keeps_output_and_leaves_result_unverified(self):
        command = (sys.executable, "-c", "import time; print('started', flush=True); time.sleep(20)")
        result = tracker.run_check(command, tracker.ROOT, 4096, 1)
        self.assertEqual(result["status"], "unverified")
        self.assertTrue(result["timed_out"])
        self.assertIsNotNone(result["exit_code"])
        self.assertEqual(result["stdout_tail"], "started\n")
        self.assertLess(result["wall_seconds"], 5)

    def test_status_reports_saved_gates_and_malformed_receipts(self):
        with tempfile.TemporaryDirectory() as directory, redirect_stdout(io.StringIO()) as output:
            root = Path(directory)
            tracker.write_receipt(root / "phase-0.json", {
                "schema": tracker.PHASE_SCHEMA, "phase": 0, "status": "unverified",
                "gates": {"shared": {"status": "unverified"}, "baseline_lock": {"status": "passed"}},
            })
            (root / "phase-1.json").write_text("[]", encoding="utf-8")
            self.assertEqual(tracker.print_status(root), 1)
        self.assertIn("Phase 0: unverified (baseline_lock=passed, shared=unverified)", output.getvalue())
        self.assertIn("Phase 1: invalid receipt", output.getvalue())
        self.assertIn("Phases without receipts: 2", output.getvalue())


class ReceiptSerializationTests(unittest.TestCase):
    def test_phase_output_is_deterministic_without_checks(self):
        with tempfile.TemporaryDirectory() as directory, \
                mock.patch.object(tracker, "run_check") as check, \
                mock.patch.object(tracker, "find_tool", return_value=None), \
                mock.patch.object(tracker, "pdk_roots", return_value=[]):
            first = Path(directory) / "first.json"
            second = Path(directory) / "second.json"
            self.assertEqual(tracker.main(["phase", "--phase", "0", "--out", str(first)]), 0)
            self.assertEqual(tracker.main(["phase", "--phase", "0", "--out", str(second)]), 0)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            expected = json.dumps(json.loads(first.read_bytes()), sort_keys=True, indent=2, allow_nan=False)
            self.assertEqual(first.read_text(encoding="utf-8"), expected + "\n")
        check.assert_not_called()

    def test_non_finite_output_is_rejected_without_replacing_receipt(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "phase-0.json"
            tracker.write_receipt(path, {"original": 1})
            previous = path.read_bytes()
            with self.assertRaises(ValueError):
                tracker.write_receipt(path, {"invalid": float("nan")})
            self.assertEqual(path.read_bytes(), previous)

    def test_read_budget_is_enforced(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "oversized.json"
            with path.open("wb") as stream:
                stream.truncate(tracker.MAX_JSON_BYTES + 1)
            with self.assertRaisesRegex(ValueError, "exceeds"):
                tracker.read_bytes(path)
            with self.assertRaisesRegex(ValueError, "exceeds"):
                tracker.fingerprint(path, tracker.MAX_JSON_BYTES)


if __name__ == "__main__":
    unittest.main()
