* SPDX-License-Identifier: Apache-2.0
* Benchmark B (Transistor View): 8-bit SAR ADC analog partition using real IHP SG13G2
* PSP103 rail-to-rail comparator (`sar_cmp_ihp`) + 8-bit R-2R/capacitive DAC (`sar_cdac_ihp`)
* with identical rail-referenced D2A bridge resistor names `R__d2a_{hi,lo}_b0..b7`.
* Caller supplies IHP `cornerMOSlv.lib` (mos_tt), `psp103.osdi`, and includes
* `sar_cmp_ihp.sp` and `sar_cdac_ihp.sp`, plus `.param VIN=...`.
.param VDD=1.2
.param VIN=0.60234375

Vdd vdd 0 DC VDD
Vss vss 0 DC 0.0
Vin vin 0 DC VIN

* Rail-referenced D2A bridges driven by `sar_ctrl.dac_code[7:0]`
R__d2a_hi_b7 b7 vdd 1e9
R__d2a_lo_b7 b7 vss 10
R__d2a_hi_b6 b6 vdd 1e9
R__d2a_lo_b6 b6 vss 10
R__d2a_hi_b5 b5 vdd 1e9
R__d2a_lo_b5 b5 vss 10
R__d2a_hi_b4 b4 vdd 1e9
R__d2a_lo_b4 b4 vss 10
R__d2a_hi_b3 b3 vdd 1e9
R__d2a_lo_b3 b3 vss 10
R__d2a_hi_b2 b2 vdd 1e9
R__d2a_lo_b2 b2 vss 10
R__d2a_hi_b1 b1 vdd 1e9
R__d2a_lo_b1 b1 vss 10
R__d2a_hi_b0 b0 vdd 1e9
R__d2a_lo_b0 b0 vss 10

Xdac vdd vss b7 b6 b5 b4 b3 b2 b1 b0 vdac sar_cdac_ihp
Xcmp vin vdac vdd vss comp_out sar_cmp_ihp
.end
