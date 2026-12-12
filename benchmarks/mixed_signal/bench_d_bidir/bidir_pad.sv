// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// Bidirectional open-drain / tri-state pad transceiver for Phase 8 Bidir Connect Module verification.
module bidir_pad (
    input  logic oe,
    input  logic dout,
    inout  wire  pad,
    output logic din
);
    assign pad = oe ? dout : 1'bz;
    assign din = pad;
endmodule
