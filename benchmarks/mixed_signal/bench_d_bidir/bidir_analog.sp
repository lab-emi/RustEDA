* SPDX-License-Identifier: Apache-2.0
* Bidirectional open-drain / tri-state pad with external 10 kOhm pull-up and 100 fF pad cap,
* plus a timed external analog pulldown/contention source (`Vext` via `Rext`) for diagnostics.
Vdd vdd 0 DC 1.2
Vss vss 0 DC 0.0
R__bidir_hi_pad pad vdd 1e9
R__bidir_lo_pad pad vss 1e9
R_pullup pad vdd 10k
C_pad    pad vss 100f
.end
