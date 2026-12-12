// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// Benchmark A: Event-driven RC + Schmitt trigger relaxation FSM.
// Drives feedback `fb_drive = ~schmitt_in` and counts rising crossings.
module rc_schmitt_fsm (
    input  logic       rst_n,
    input  logic       schmitt_in,
    output logic       fb_drive,
    output logic [3:0] cycle_count
);
    assign fb_drive = rst_n ? (~schmitt_in) : 1'b0;

    always_ff @(posedge schmitt_in or negedge rst_n) begin
        if (!rst_n) begin
            cycle_count <= 4'd0;
        end else begin
            cycle_count <= cycle_count + 4'd1;
        end
    end
endmodule
