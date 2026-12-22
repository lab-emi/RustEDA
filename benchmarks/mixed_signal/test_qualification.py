# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Hermetic controls for the mixed-signal campaign and Liberty-to-SDF conversion."""
from __future__ import annotations

import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import eval_adc_metrics, run_mixed_signal_campaign as campaign, run_phase9_e2e, spef_to_sdf
else:
    import eval_adc_metrics
    import run_mixed_signal_campaign as campaign
    import run_phase9_e2e
    import spef_to_sdf


class CampaignTests(unittest.TestCase):
    def test_midpoint_permutations_and_shifted_ramp(self):
        eval_adc_metrics.self_test()

    def test_crossings_and_sweep_require_equal_lengths_and_order(self):
        event = {"to": "1", "time_fs": 202}
        oracle = {"dir": "rising", "edge": 1, "t_fs": 200}
        self.assertEqual(campaign.crossing_errors([event], [oracle], "test"), [2])
        for actual, expected in [([], []), ([event], []), ([], [oracle]), ([event] * 2, [oracle])]:
            with self.assertRaises(ValueError):
                campaign.crossing_errors(actual, expected, "test")
        with self.assertRaisesRegex(ValueError, "polarity"):
            campaign.crossing_errors([{**event, "to": "0"}], [oracle], "test")
        for idx in [[0], [1, 0], [0, 0], [0, 1, 2]]:
            with self.assertRaises(ValueError):
                campaign.check_sweep_length([{"idx": i} for i in idx], 2)

    def test_cargo_requires_a_test_that_actually_passed(self):
        def check(output):
            proc = subprocess.CompletedProcess(["cargo"], 0, stdout=output, stderr="")
            with patch.object(run_phase9_e2e.subprocess, "run", return_value=proc):
                return run_phase9_e2e._run_cargo_release_test(Path.cwd(), Path.cwd(), ["filter"])

        no_tests = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored;\n"
        for output in ["", no_tests, "running 1 test\ntest result: ok. 0 passed; 0 failed; 1 ignored;"]:
            with self.assertRaisesRegex(RuntimeError, "no passing tests"):
                check(output)
        check(no_tests + "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n")


LIBERTY = """
library (test) {
    time_unit : "1ps";
    capacitive_load_unit (1,ff);
    lu_table_template (delay) {
        variable_1 : input_net_transition;
        variable_2 : total_output_net_capacitance;
        index_1 ("10,30");
        index_2 ("1,3");
    }
    cell (BUF) {
        pin(A) { direction : input; capacitance : 1; }
        pin(Y) {
            direction : output; function : "A";
            timing() {
                related_pin : "A";
                cell_rise(delay) { values("10,20", "30,40"); }
                cell_fall(delay) { values("20,30", "40,50"); }
            }
        }
    }
}
"""

SPEF = """
*DESIGN "top"
*DESIGN_FLOW "PIN_CAP NONE"
*C_UNIT 1 FF
*R_UNIT 1 OHM
*D_NET net 1
*CONN
*I u:Y O
*I v:A I
*CAP
1 v:A 1
*RES
1 u:Y v:A 100
*END
*D_NET out 3
*CONN
*I v:Y O
*P out O
*END
"""


class LibertySdfTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.lib, self.spef, self.verilog, self.out = (
            root / name for name in ("test.lib", "test.spef", "test.v", "test.sdf")
        )
        self.lib.write_text(LIBERTY)
        self.spef.write_text(SPEF)
        self.verilog.write_text("BUF u (.A(a), .Y(net));\nBUF v (.A(net), .Y(out));\n")

    def convert(self):
        return spef_to_sdf.convert(self.spef, self.verilog, self.lib, self.out, input_slew_ns=0.02)

    def test_nldm_units_interpolation_and_excluded_sink_caps(self):
        summary = self.convert()
        self.assertEqual(summary["cell_iopath_arcs"], 2)
        self.assertEqual(summary["interconnect_arcs"], 1)
        self.assertEqual(summary["clamped_axis_lookups"], 0)
        self.assertRegex(summary["liberty_sha256"], r"^sha256:[0-9a-f]{64}$")
        sdf = self.out.read_text()
        # 20 ps input transition and a 1 fF wire driving a 1 fF pin (100 Ohm * 2 fF = 0.000200 ns).
        self.assertIn("(IOPATH A Y (0.025000) (0.035000))", sdf)
        self.assertIn("(IOPATH A Y (0.030000) (0.040000))", sdf)
        self.assertIn("(INTERCONNECT u/Y v/A (0.000200) (0.000200))", sdf)

    def test_incomplete_or_uncharacterized_delays_are_errors(self):
        for lib in [
            LIBERTY.replace("cell (BUF)", "cell (OTHER)"),
            LIBERTY.replace("cell_rise", "rise_transition"),
            LIBERTY.replace("30,40", "30"),
            LIBERTY.replace("10,30", "10,10"),
            LIBERTY.replace("1ps", "1bad"),
        ]:
            self.lib.write_text(lib)
            with self.assertRaises(ValueError):
                self.convert()
            self.assertFalse(self.out.exists())

    def test_unknown_cells_and_mixed_positional_pins_are_not_skipped(self):
        self.verilog.write_text("BUF u (.A(a), .Y(net)); UNKNOWN v (.A(net), .Y(out));")
        with self.assertRaisesRegex(ValueError, "UNKNOWN"):
            self.convert()
        self.verilog.write_text("BUF u (.A(a), net); BUF v (.A(net), .Y(out));")
        with self.assertRaisesRegex(ValueError, "named pin"):
            self.convert()

    def test_disconnected_or_invalid_loads_are_errors(self):
        for text in [
            SPEF.replace("1 u:Y v:A 100", ""),
            SPEF.replace("*I v:A I", "*I v:A O"),
            SPEF.replace("1 FF", "1 UNKNOWN"),
            SPEF.replace("net 1", "net nan"),
        ]:
            self.spef.write_text(text)
            with self.assertRaises(ValueError):
                self.convert()


if __name__ == "__main__":
    unittest.main()
