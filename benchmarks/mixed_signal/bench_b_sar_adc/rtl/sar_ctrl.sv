// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// 8-bit Successive Approximation Register (SAR) ADC digital controller.
// Synthesizable with RustSys and simulatable in RustSim / rusteda-ams.
module sar_ctrl (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       start,
    input  logic       comp_out,
    output logic       sample_en,
    output logic       cmp_clk,
    output logic [7:0] dac_code,
    output logic [7:0] dout,
    output logic       eoc
);
    // state 0: IDLE / SAMPLE
    // state 1..8: bit trials for bit 7 down to bit 0
    logic [3:0] state;
    logic [7:0] trial;
    logic [7:0] bit_mask;

    assign sample_en = (state == 4'd0);
    // Synchronous glitch-free comparator enable strobe (avoids combinational gating on CTS clock root).
    assign cmp_clk   = (state != 4'd0);
    assign dac_code  = trial;

    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            state    <= 4'd0;
            trial    <= 8'd0;
            bit_mask <= 8'd0;
            dout     <= 8'd0;
            eoc      <= 1'b0;
        end else begin
            case (state)
                4'd0: begin
                    eoc <= 1'b0;
                    if (start) begin
                        state    <= 4'd1;
                        trial    <= 8'b1000_0000;
                        bit_mask <= 8'b1000_0000;
                    end else begin
                        trial    <= 8'd0;
                        bit_mask <= 8'd0;
                    end
                end
                4'd8: begin
                    // Final LSB trial (bit 0)
                    if (comp_out) begin
                        dout  <= trial;
                        trial <= trial;
                    end else begin
                        dout  <= trial & (~bit_mask);
                        trial <= trial & (~bit_mask);
                    end
                    eoc      <= 1'b1;
                    state    <= 4'd0;
                    bit_mask <= 8'd0;
                end
                default: begin
                    // Bit trials for bits 7..1
                    if (comp_out) begin
                        trial <= trial | (bit_mask >> 1);
                    end else begin
                        trial <= (trial & (~bit_mask)) | (bit_mask >> 1);
                    end
                    bit_mask <= bit_mask >> 1;
                    state    <= state + 4'd1;
                    eoc      <= 1'b0;
                end
            endcase
        end
    end
endmodule
