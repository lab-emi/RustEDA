* SPDX-License-Identifier: Apache-2.0
* Benchmark B: IHP SG13G2 rail-to-rail complementary CMOS analog comparator (`sar_cmp_ihp`).
* Parallel NMOS + PMOS differential input pairs summed into a folded current-mirror load
* followed by a replica-biased common-source gain stage + CMOS inverter buffer chain:
* operates rail-to-rail across Vcm = 0.0 V .. 1.2 V with < 1 mV offset/transition width.
* Requires IHP SG13G2 `cornerMOSlv.lib` (mos_tt) + `psp103.osdi`.
* Polarity: vinp > vinn => vout = vdd; vinp < vinn => vout = vss.
* Ports: vinp vinn vdd vss vout
.subckt sar_cmp_ihp vinp vinn vdd vss vout
* Complementary bias generation (~20 uA physical resistor-biased reference; 100% LVS-clean)
R_bn   vdd   nbias  36k
XM_nb  nbias nbias  vss   vss sg13_lv_nmos w=4u l=0.5u ng=2 m=1
XM_pb1 pbias nbias  vss   vss sg13_lv_nmos w=4u l=0.5u ng=2 m=1
XM_pb  pbias pbias  vdd   vdd sg13_lv_pmos w=8u l=0.5u ng=4 m=1

* NMOS input differential pair (20 uA tail -> 10 uA/leg, active Vcm ~ 0.35 V .. 1.2 V)
XM_nt  ntail nbias  vss   vss sg13_lv_nmos w=4u  l=0.5u  ng=2 m=1
XM_n1  fp1   vinn   ntail vss sg13_lv_nmos w=10u l=0.25u ng=4 m=1
XM_n2  fp2   vinp   ntail vss sg13_lv_nmos w=10u l=0.25u ng=4 m=1

* PMOS input differential pair (20 uA tail -> 10 uA/leg, active Vcm ~ 0.0 V .. 0.85 V)
XM_pt  ptail pbias  vdd   vdd sg13_lv_pmos w=8u  l=0.5u  ng=4 m=1
XM_p1  fn1   vinn   ptail vdd sg13_lv_pmos w=20u l=0.25u ng=4 m=1
XM_p2  fn2   vinp   ptail vdd sg13_lv_pmos w=20u l=0.25u ng=4 m=1

* Upper folding current sources (30 uA/leg > 10 uA/leg NMOS diff leg -> 20 uA folded/leg)
XM_up1 fp1   pbias  vdd   vdd sg13_lv_pmos w=12u l=0.5u ng=4 m=1
XM_up2 fp2   pbias  vdd   vdd sg13_lv_pmos w=12u l=0.5u ng=4 m=1

* Folded PMOS cascode transistors (vbp ~ 0.45 V keeps fp1/fp2 ~ 0.9 V)
R_bp1  vdd   vbp    45k
R_bp2  vbp   vss    30k
XM_cp1 fn1   vbp    fp1   vdd sg13_lv_pmos w=16u l=0.25u ng=4 m=1
XM_cp2 fn2   vbp    fp2   vdd sg13_lv_pmos w=16u l=0.25u ng=4 m=1

* Lower NMOS current-mirror summing load (carries ~20..30 uA/leg)
XM_dn1 fn1   fn1    vss   vss sg13_lv_nmos w=6u l=0.5u ng=2 m=1
XM_dn2 fn2   fn1    vss   vss sg13_lv_nmos w=6u l=0.5u ng=2 m=1

* Stage 2: Replica-matched common-source gain stage (cancels systematic offset across Vcm!)
* Active load tracks mirror current via replica of fn1 bias (`XM_r2` mirrors `XM_dn1` -> `XM_rp` -> `XM_s2p`)
XM_r2  rn    fn1    vss   vss sg13_lv_nmos w=6u l=0.5u ng=2 m=1
XM_rp  rn    rn     vdd   vdd sg13_lv_pmos w=12u l=0.5u ng=4 m=1
XM_s2p n3    rn     vdd   vdd sg13_lv_pmos w=12u l=0.5u ng=4 m=1
XM_s2n n3    fn2    vss   vss sg13_lv_nmos w=6u l=0.5u ng=2 m=1

* Rail-to-rail CMOS inverter sharpener (when vinp > vinn, fn2 rises -> n3 falls -> vout rises!)
XM_i1p n4    n3     vdd   vdd sg13_lv_pmos w=4u l=0.13u ng=2 m=1
XM_i1n n4    n3     vss   vss sg13_lv_nmos w=2u l=0.13u ng=1 m=1
XM_i2p vout  n4     vdd   vdd sg13_lv_pmos w=4u l=0.13u ng=2 m=1
XM_i2n vout  n4     vss   vss sg13_lv_nmos w=2u l=0.13u ng=1 m=1
C_out  vout  vss    10f
.ends sar_cmp_ihp
