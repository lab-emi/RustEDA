* SPDX-License-Identifier: Apache-2.0
* Benchmark B (SKY130A 3-PDK parity): Rail-to-rail complementary CMOS analog comparator.
* Requires SKY130A `sky130.lib.spice` (`tt`) with `.options scale=1u`.
* Ports: vinp vinn vdd vss vout
.subckt sar_cmp_sky130 vinp vinn vdd vss vout
R_bn   vdd   nbias  50k
XM_nb  nbias nbias  vss   vss sky130_fd_pr__nfet_01v8 w=4  l=0.5
XM_pb1 pbias nbias  vss   vss sky130_fd_pr__nfet_01v8 w=4  l=0.5
XM_pb  pbias pbias  vdd   vdd sky130_fd_pr__pfet_01v8 w=8  l=0.5

XM_nt  ntail nbias  vss   vss sky130_fd_pr__nfet_01v8 w=4  l=0.5
XM_n1  fp1   vinn   ntail vss sky130_fd_pr__nfet_01v8 w=10 l=0.25
XM_n2  fp2   vinp   ntail vss sky130_fd_pr__nfet_01v8 w=10 l=0.25

XM_pt  ptail pbias  vdd   vdd sky130_fd_pr__pfet_01v8 w=8  l=0.5
XM_p1  fn1   vinn   ptail vdd sky130_fd_pr__pfet_01v8 w=20 l=0.25
XM_p2  fn2   vinp   ptail vdd sky130_fd_pr__pfet_01v8 w=20 l=0.25

XM_up1 fp1   pbias  vdd   vdd sky130_fd_pr__pfet_01v8 w=12 l=0.5
XM_up2 fp2   pbias  vdd   vdd sky130_fd_pr__pfet_01v8 w=12 l=0.5

R_bp1  vdd   vbp    45k
R_bp2  vbp   vss    30k
XM_cp1 fn1   vbp    fp1   vdd sky130_fd_pr__pfet_01v8 w=16 l=0.25
XM_cp2 fn2   vbp    fp2   vdd sky130_fd_pr__pfet_01v8 w=16 l=0.25

XM_dn1 fn1   fn1    vss   vss sky130_fd_pr__nfet_01v8 w=6  l=0.5
XM_dn2 fn2   fn1    vss   vss sky130_fd_pr__nfet_01v8 w=6  l=0.5

XM_r2  rn    fn1    vss   vss sky130_fd_pr__nfet_01v8 w=6  l=0.5
XM_rp  rn    rn     vdd   vdd sky130_fd_pr__pfet_01v8 w=12 l=0.5
XM_s2p n3    rn     vdd   vdd sky130_fd_pr__pfet_01v8 w=12 l=0.5
XM_s2n n3    fn2    vss   vss sky130_fd_pr__nfet_01v8 w=6  l=0.5

XM_i1p n4    n3     vdd   vdd sky130_fd_pr__pfet_01v8 w=4  l=0.15
XM_i1n n4    n3     vss   vss sky130_fd_pr__nfet_01v8 w=2  l=0.15
XM_i2p vout  n4     vdd   vdd sky130_fd_pr__pfet_01v8 w=4  l=0.15
XM_i2n vout  n4     vss   vss sky130_fd_pr__nfet_01v8 w=2  l=0.15
C_out  vout  vss    10f
.ends sar_cmp_sky130
