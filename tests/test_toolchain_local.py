"""Portable local toolchain configuration & verification controls."""
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from integration import toolchain

ROOT = Path(__file__).resolve().parents[1]


class LocalToolchainTests(unittest.TestCase):
    def setUp(self):
        parent = ROOT / ".work/test-fixtures"
        parent.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="toolchain-", dir=parent)
        self.root = Path(self.tmp.name)
        self.project = self.root / "modules/RustROAD"
        (self.project / "fixtures/flow").mkdir(parents=True)
        # Simulated archived Linux author-host manifests with non-matching hashes & overlay paths
        (self.project / "fixtures/flow/rtl2gds-tools.json").write_text(json.dumps({
            "schema": "rustroad.rtl2gds-tools.v1",
            "tools": {
                "rustsys": {"path": ".work/tools/rustsys", "sha256": "0" * 64},
                "rusteda": {"path": ".work/tools/rusteda", "sha256": "1" * 64},
                "ruststa": {"path": ".work/tools/ruststa", "sha256": "2" * 64},
                "verilator": {"path": ".work/tools/verilator", "sha256": "3" * 64},
                "opensta": {"path": ".work/tools/opensta", "sha256": "4" * 64},
                "yosys": {"path": ".work/tools/yosys", "sha256": "5" * 64},
                "gnu_time": {"path": ".work/tools/time", "sha256": "6" * 64},
                "ngspice": {"path": ".work/tools/ngspice", "sha256": "7" * 64},
            },
        }))
        (self.project / "fixtures/flow/signoff-pinned.json").write_text(json.dumps({
            "schema": "rustroad.signoff-manifest.v1",
            "pdks": {"sky130": {"host_root": "/home/author/.local/share/containers/storage/overlay/fake"}},
        }))

    def tearDown(self):
        self.tmp.cleanup()

    def _make_exe(self, path: Path, content: str = "#!/bin/sh\nexit 0\n"):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        path.chmod(0o755)
        return path

    def test_local_configure_discovers_local_builds_and_docker_without_strict_pins(self):
        rusteda = self._make_exe(self.root / ".work/target/RustEDA/release/rusteda")
        rustsys = self._make_exe(self.root / ".work/target/RustSys/release/rustsys")
        rustroad = self._make_exe(self.root / ".work/target/RustROAD/debug/rustroad")
        fake_bin = self.root / "fake-bin"
        docker = self._make_exe(fake_bin / "docker")
        verilator = self._make_exe(fake_bin / "verilator")
        sta = self._make_exe(fake_bin / "sta")
        out = self.root / ".work/integration/toolchain.json"

        with mock.patch.dict(os.environ, {"PATH": str(fake_bin)}):
            res = toolchain.main(["configure", "--output", str(out)], root=self.root)
        self.assertTrue(res["ok"], res)
        self.assertEqual(res["mode"], "local")
        self.assertEqual(res["status"], "ready")
        self.assertEqual(res["errors"], [])
        self.assertIn("rusteda", res["available_native_engines"])
        self.assertIn("rustsys", res["available_native_engines"])
        self.assertIn("rustroad", res["available_native_engines"])
        self.assertIn("ruststa", res["missing_native_engines"])
        self.assertIn("docker", res["available_external_tools"])
        self.assertIn("verilator", res["available_external_tools"])
        self.assertIn("opensta", res["available_external_tools"])
        self.assertIn("yosys", res["missing_optional_tools"])
        self.assertTrue(any("./dev build" in w for w in res["warnings"]), res)

        lock = json.loads(out.read_text())
        self.assertEqual(Path(lock["programs"]["flow_driver"]["path"]), rusteda.resolve())
        self.assertEqual(Path(lock["programs"]["rustsys"]["path"]), rustsys.resolve())
        self.assertEqual(Path(lock["programs"]["rustroad"]["path"]), rustroad.resolve())
        self.assertEqual(Path(lock["programs"]["docker"]["path"]), docker.resolve())
        self.assertEqual(lock["programs"]["container_runtime"]["kind"], "docker")
        self.assertEqual(Path(lock["programs"]["verilator"]["path"]), verilator.resolve())
        self.assertFalse(lock["programs"]["verilator"]["qualified_pin_match"])
        self.assertEqual(Path(lock["programs"]["opensta"]["path"]), sta.resolve())
        self.assertFalse(lock["programs"]["opensta"]["qualified_pin_match"])

        # Local verify checks all recorded binary SHA-256 hashes without needing Podman or overlay paths
        verified = toolchain.main(["verify", "--config", str(out)], root=self.root)
        self.assertTrue(verified["ok"], verified)
        self.assertEqual(verified["mode"], "local")
        self.assertEqual(verified["identity"]["status"], "local_verified")

        # Tampering with a recorded binary is still rejected by verify
        rustsys.write_text("#!/bin/sh\n# modified\nexit 0\n")
        with self.assertRaisesRegex(ValueError, "toolchain identity changed: rustsys"):
            toolchain.main(["verify", "--config", str(out)], root=self.root)

    def test_local_configure_reports_missing_flow_driver_with_build_hint(self):
        fake_bin = self.root / "empty-bin"
        fake_bin.mkdir()
        out = self.root / ".work/integration/toolchain.json"
        with mock.patch.dict(os.environ, {"PATH": str(fake_bin)}):
            res = toolchain.main(["configure", "--output", str(out)], root=self.root)
        self.assertFalse(res["ok"])
        self.assertEqual(res["status"], "unverified")
        self.assertTrue(any("./dev build RustEDA" in err for err in res["errors"]), res)

    def test_strict_pins_still_enforces_exact_hashes_and_podman(self):
        self._make_exe(self.root / ".work/target/RustEDA/release/rusteda")
        self._make_exe(self.root / ".work/target/RustSys/release/rustsys")
        fake_bin = self.root / "strict-bin"
        self._make_exe(fake_bin / "verilator")
        out = self.root / ".work/integration/strict.json"
        with mock.patch.dict(os.environ, {"PATH": str(fake_bin)}):
            res = toolchain.main(["configure", "--strict-pins", "--output", str(out)], root=self.root)
        self.assertFalse(res["ok"])
        self.assertEqual(res["mode"], "strict_pins")
        self.assertTrue(any("differs from qualified SHA-256" in err for err in res["errors"]), res)
        self.assertTrue(any("podman: unavailable" in err for err in res["errors"]), res)


if __name__ == "__main__":
    unittest.main()
