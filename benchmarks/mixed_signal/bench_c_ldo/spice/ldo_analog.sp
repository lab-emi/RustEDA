* SPDX-License-Identifier: Apache-2.0
* Benchmark C: Digitally-Assisted LDO analog plant driven by 6-bit D2A trim code `trim_code[5:0]`.
* Regulated target Vref = 0.9 V from Vin = 1.2 V across a 1 mA -> 20 mA load step.
Vdd   vdd   0 DC 1.2
Vss   vss   0 DC 0.0
Vref  vref  0 DC 0.9

* 6-bit binary-weighted PMOS-equivalent switched pass conductances driven by D2A bit bridges
* Base leakage / always-on keep-alive path
R_base vdd vout 1200

* D2A bit nodes `t0..t5` (0 V or 1.2 V) modulate binary-weighted pass legs via switches/conductances
R__d2a_hi_t0 t0 vdd 1e9
R__d2a_lo_t0 t0 vss 100
R__d2a_hi_t1 t1 vdd 1e9
R__d2a_lo_t1 t1 vss 100
R__d2a_hi_t2 t2 vdd 1e9
R__d2a_lo_t2 t2 vss 100
R__d2a_hi_t3 t3 vdd 1e9
R__d2a_lo_t3 t3 vss 100
R__d2a_hi_t4 t4 vdd 1e9
R__d2a_lo_t4 t4 vss 100
R__d2a_hi_t5 t5 vdd 1e9
R__d2a_lo_t5 t5 vss 100

S_p0 vdd vout t0 vss SW_B0
S_p1 vdd vout t1 vss SW_B1
S_p2 vdd vout t2 vss SW_B2
S_p3 vdd vout t3 vss SW_B3
S_p4 vdd vout t4 vss SW_B4
S_p5 vdd vout t5 vss SW_B5

.model SW_B0 SW(VT=0.6 VH=-0.05 RON=640  ROFF=1e8)
.model SW_B1 SW(VT=0.6 VH=-0.05 RON=320  ROFF=1e8)
.model SW_B2 SW(VT=0.6 VH=-0.05 RON=160  ROFF=1e8)
.model SW_B3 SW(VT=0.6 VH=-0.05 RON=80   ROFF=1e8)
.model SW_B4 SW(VT=0.6 VH=-0.05 RON=40   ROFF=1e8)
.model SW_B5 SW(VT=0.6 VH=-0.05 RON=20   ROFF=1e8)

* Output capacitor (10 nF) with 0.1 ohm ESR + pulsed load current step (1 mA -> 20 mA at 1 us)
R_esr vout vcap 0.1
C_out vcap 0 10n
I_load vout 0 PULSE(1m 20m 1u 10n 10n 5u 20u)

* Error sense node `verr` rail-bounded to [0, 1.2 V] around 0.6 V for A2D comparator (`vout_low`)
B_err verr 0 V = 0.6 + 0.6 * tanh(200.0 * (V(vref) - V(vout)))
R_err verr 0 100k
.end
