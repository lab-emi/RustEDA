* SPDX-License-Identifier: Apache-2.0
* Benchmark B (Functional View): 8-bit SAR ADC analog partition using compiled Verilog-A
* OSDI models (`sar_cmp.osdi` + `sar_cdac.osdi`) with rail-referenced D2A bridges on `b7..b0`.
* Caller supplies `.osdi` paths for `sar_cmp.osdi` and `sar_cdac.osdi`, plus `.param VIN=...`.
.param VDD=1.2
.param VIN=0.60234375

.model cmp_va sar_cmp (gain=2000 rout=500 cout=50f)
.model dac_va sar_cdac (rout=200 cout=256f)

Vdd vdd 0 DC VDD
Vss vss 0 DC 0.0
Vin vin 0 DC VIN

* Rail-referenced D2A bridges driven by `sar_ctrl.dac_code[7:0]`
R__d2a_hi_b7 b7 vdd 1e9
R__d2a_lo_b7 b7 vss 50
R__d2a_hi_b6 b6 vdd 1e9
R__d2a_lo_b6 b6 vss 50
R__d2a_hi_b5 b5 vdd 1e9
R__d2a_lo_b5 b5 vss 50
R__d2a_hi_b4 b4 vdd 1e9
R__d2a_lo_b4 b4 vss 50
R__d2a_hi_b3 b3 vdd 1e9
R__d2a_lo_b3 b3 vss 50
R__d2a_hi_b2 b2 vdd 1e9
R__d2a_lo_b2 b2 vss 50
R__d2a_hi_b1 b1 vdd 1e9
R__d2a_lo_b1 b1 vss 50
R__d2a_hi_b0 b0 vdd 1e9
R__d2a_lo_b0 b0 vss 50

Ndac vdd vss b7 b6 b5 b4 b3 b2 b1 b0 vdac dac_va
Ncmp vin vdac vdd vss comp_out cmp_va
.end
