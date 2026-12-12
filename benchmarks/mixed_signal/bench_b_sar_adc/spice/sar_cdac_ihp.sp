* SPDX-License-Identifier: Apache-2.0
* Benchmark B: 8-bit binary-weighted R-2R / capacitive DAC (`sar_cdac_ihp`).
* Produces exact Vdac = Vref * (sum_{k=0..7} b_k * 2^k) / 256 when driven by rail-referenced
* digital bit lines `b7..b0` (`0 V` / `Vref`), with realistic 256 fF output capacitance.
.subckt sar_cdac_ihp vref vss b7 b6 b5 b4 b3 b2 b1 b0 vdac
* Classic R-2R ladder (R = 4 kOhm, 2R = 8 kOhm) -> constant output impedance R = 4 kOhm
R_term n0 vss 8k
R_b0 b0 n0 8k
R_s0 n0 n1 4k
R_b1 b1 n1 8k
R_s1 n1 n2 4k
R_b2 b2 n2 8k
R_s2 n2 n3 4k
R_b3 b3 n3 8k
R_s3 n3 n4 4k
R_b4 b4 n4 8k
R_s4 n4 n5 4k
R_b5 b5 n5 8k
R_s5 n5 n6 4k
R_b6 b6 n6 8k
R_s6 n6 vdac 4k
R_b7 b7 vdac 8k
C_dac vdac vss 256f
* Small reference loading bleeder to keep vref node well-conditioned
R_ref vref vss 1meg
.ends sar_cdac_ihp
