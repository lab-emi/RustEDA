* SPDX-License-Identifier: Apache-2.0
* Benchmark B (GF180MCU D 3-PDK parity): Rail-to-rail complementary CMOS analog comparator.
* Requires GF180MCU D `design.spice` + `sm141064.spice` (`typical`).
* Ports: vinp vinn vdd vss vout
.subckt sar_cmp_gf180 vinp vinn vdd vss vout
R_bn   vdd   nbias  40k
M_nb   nbias nbias  vss   vss nfet_03v3 w=4u  l=0.5u
M_pb1  pbias nbias  vss   vss nfet_03v3 w=4u  l=0.5u
M_pb   pbias pbias  vdd   vdd pfet_03v3 w=8u  l=0.5u

M_nt   ntail nbias  vss   vss nfet_03v3 w=4u  l=0.5u
M_n1   fp1   vinn   ntail vss nfet_03v3 w=10u l=0.35u
M_n2   fp2   vinp   ntail vss nfet_03v3 w=10u l=0.35u

M_pt   ptail pbias  vdd   vdd pfet_03v3 w=8u  l=0.5u
M_p1   fn1   vinn   ptail vdd pfet_03v3 w=20u l=0.35u
M_p2   fn2   vinp   ptail vdd pfet_03v3 w=20u l=0.35u

M_up1  fp1   pbias  vdd   vdd pfet_03v3 w=12u l=0.5u
M_up2  fp2   pbias  vdd   vdd pfet_03v3 w=12u l=0.5u

R_bp1  vdd   vbp    30k
R_bp2  vbp   vss    45k
M_cp1  fn1   vbp    fp1   vdd pfet_03v3 w=16u l=0.35u
M_cp2  fn2   vbp    fp2   vdd pfet_03v3 w=16u l=0.35u

M_dn1  fn1   fn1    vss   vss nfet_03v3 w=6u  l=0.5u
M_dn2  fn2   fn1    vss   vss nfet_03v3 w=6u  l=0.5u

M_r2   rn    fn1    vss   vss nfet_03v3 w=6u  l=0.5u
M_rp   rn    rn     vdd   vdd pfet_03v3 w=12u l=0.5u
M_s2p  n3    rn     vdd   vdd pfet_03v3 w=12u l=0.5u
M_s2n  n3    fn2    vss   vss nfet_03v3 w=6u  l=0.5u

M_i1p  n4    n3     vdd   vdd pfet_03v3 w=4u  l=0.28u
M_i1n  n4    n3     vss   vss nfet_03v3 w=2u  l=0.28u
M_i2p  vout  n4     vdd   vdd pfet_03v3 w=4u  l=0.28u
M_i2n  vout  n4     vss   vss nfet_03v3 w=2u  l=0.28u
C_out  vout  vss    10f
.ends sar_cmp_gf180
