* SPDX-License-Identifier: Apache-2.0
* Benchmark A: Linear RC network driven by a rail-referenced D2A bridge (`fb_drive`)
* with sensing node `vc` monitored by an A2D Schmitt trigger (`V_H = 0.8 V`, `V_L = 0.4 V`).
* Exact analytical switching time from `V0` toward `Vdd=1.2 V` with `R=10k, C=1p` (`tau=10ns`):
*   t_cross = -tau * ln((V_target - V_th) / (V_target - V0))
Vdd vdd 0 DC 1.2
Vss vss 0 DC 0.0
R__d2a_hi_fb drv vdd 1e9
R__d2a_lo_fb drv vss 10
R1 drv vc 10k
C1 vc 0 1p
.end
