"""PULPissimo preparation repairs; no EDA tool or source checkout is read.

Estimate <64 MiB RSS: one small in-memory fixture and one test worker. Run
under 1 GiB / 60 s.
"""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from integration.pulpissimo_soc.ihp import simulate_ihp_sram as simulation
from integration.pulpissimo_soc.prepare import fix_sv2v_apb_interface, prepare_converted, strip_translate_off


class PrepareRepairs(unittest.TestCase):
    def test_conversion_keeps_width_of_concatenated_operand(self):
        source = """module widths(input [31:0] payload, output [15:0] packed_value);
function automatic [7:0] sv2v_cast_8;
    input [31:0] data;
    sv2v_cast_8 = data[7:0];
endfunction
assign packed_value = {8'ha5, sv2v_cast_8(payload)};
endmodule
"""
        fixed, stats = prepare_converted(source)
        self.assertEqual(fixed, source)
        self.assertEqual(stats["identity_cast_substitutions_or_functions"], 0)

    def test_dropped_apb_interface_connects_to_plain_ports(self):
        source = """module wrapper(
  output wire [31:0] apb_paddr_o,
  input wire [31:0] apb_prdata_i
);
  pulp_soc i_pulp_soc(
    .apb_chip_ctrl_master_paddr_o(pulpissimo_soc_wrapper.apb_chip_ctrl_master.paddr),
    .apb_chip_ctrl_master_pprot_o(pulpissimo_soc_wrapper.apb_chip_ctrl_master.pprot),
    .apb_chip_ctrl_master_prdata_i(pulpissimo_soc_wrapper.apb_chip_ctrl_master.prdata)
  );
  assign apb_paddr_o = apb_chip_ctrl_master.paddr;
  assign apb_chip_ctrl_master.pready = 1'b1;
endmodule
"""
        fixed, repairs = fix_sv2v_apb_interface(source)
        self.assertNotIn('pulpissimo_soc_wrapper.apb_chip_ctrl_master', fixed)
        self.assertNotIn('apb_chip_ctrl_master.', fixed)
        self.assertIn('.apb_chip_ctrl_master_paddr_o(apb_paddr_o)', fixed)
        self.assertIn('.apb_chip_ctrl_master_prdata_i(apb_prdata_i)', fixed)
        self.assertEqual(repairs, 5)

    def test_translate_off_blocks_are_removed(self):
        source = """module m;
  // pragma translate_off
  initial $display("simulation only");
  // pragma translate_on
  assign y = a;
endmodule
"""
        fixed, blocks = strip_translate_off(source)
        self.assertEqual(blocks, 1)
        self.assertNotIn('simulation only', fixed)
        self.assertIn('assign y = a;', fixed)


class AdapterReceipts(unittest.TestCase):
    def test_pass_requires_completion_and_no_diagnostics(self):
        marker = simulation.SUCCESS
        self.assertTrue(simulation.passed(0, marker + "\n", True))
        self.assertFalse(simulation.passed(1, marker, True))
        for bad in ("NO PASS", "BYPASS", "PASS", marker + "\n" + marker,
                    marker + "\n%Error: stopped", "FAIL\n" + marker):
            with self.subTest(output=bad):
                self.assertFalse(simulation.passed(0, bad, True))

    def test_custom_run_does_not_inherit_coverage_or_leave_a_stale_pass(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            wrapper = folder / "wrapper.v"
            wrapper.write_text("module tc_sram #(parameter W=32)(); endmodule")
            custom = folder / "custom.v"
            custom.write_text("module tb; endmodule")
            for filename in ("RM_IHPSG13_1P_1024x32_c2_bm_bist.v", "RM_IHPSG13_1P_core_behavioral_bm_bist.v"):
                (folder / filename).touch()
            receipt = folder / "out" / "result.json"
            args = ["simulate", "--wrapper", str(wrapper), "--ihp-verilog", work,
                    "--workdir", str(receipt.parent), "--tb", str(custom)]
            with patch("sys.argv", args), patch("builtins.print"), patch.object(simulation.subprocess, "run") as run:
                run.return_value = subprocess.CompletedProcess([], 0, stdout="PASS custom\n")
                self.assertEqual(simulation.main(), 0)
                data = json.loads(receipt.read_text())
                self.assertEqual(data["result"], "pass")
                self.assertIsNone(data["coverage"])
                self.assertEqual(data["testbench"]["sha256"], simulation.digest(custom))
                run.return_value = subprocess.CompletedProcess([], 0, stdout="BYPASS\n")
                self.assertEqual(simulation.main(), 1)
                self.assertEqual(json.loads(receipt.read_text())["result"], "fail")
                wrapper.write_text("")
                with self.assertRaises(SystemExit):
                    simulation.main()
                self.assertEqual(json.loads(receipt.read_text())["result"], "unverified")


if __name__ == '__main__':
    unittest.main()
