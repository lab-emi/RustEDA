// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// Benchmark C: Digitally-Assisted LDO 6-bit saturating up/down trim loop controller.
module ldo_ctrl (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       vout_low,
    output logic [5:0] trim_code
);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            trim_code <= 6'd16;
        end else if (vout_low) begin
            if (trim_code != 6'd63) begin
                trim_code <= trim_code + 6'd1;
            end
        end else begin
            if (trim_code != 6'd0) begin
                trim_code <= trim_code - 6'd1;
            end
        end
    end
endmodule
