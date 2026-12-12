// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

`timescale 1ns/1ps

module tb_sar_ctrl;
    reg        clk;
    reg        rst_n;
    reg        start;
    reg  [7:0] target_code;
    wire       comp_out;
    wire       sample_en;
    wire       cmp_clk;
    wire [7:0] dac_code;
    wire [7:0] dout;
    wire       eoc;

    assign comp_out = (target_code >= dac_code) ? 1'b1 : 1'b0;

    sar_ctrl dut (
        .clk       (clk),
        .rst_n     (rst_n),
        .start     (start),
        .comp_out  (comp_out),
        .sample_en (sample_en),
        .cmp_clk   (cmp_clk),
        .dac_code  (dac_code),
        .dout      (dout),
        .eoc       (eoc)
    );

    integer code;
    integer errors;

    initial begin
        clk = 1'b0;
        forever #5 clk = ~clk;
    end

    initial begin
        rst_n       = 1'b0;
        start       = 1'b0;
        target_code = 8'd0;
        errors      = 0;

        #12;
        rst_n = 1'b1;

        for (code = 0; code < 256; code = code + 1) begin
            @(negedge clk);
            target_code = code[7:0];
            start       = 1'b1;
            @(negedge clk);
            start       = 1'b0;

            // Wait for end-of-conversion
            @(posedge eoc);
            @(negedge clk);
            if (dout !== code[7:0]) begin
                $display("FAIL code=%0d got=%0d", code, dout);
                errors = errors + 1;
            end
        end

        if (errors == 0) begin
            $display("PASS 256/256 codes matched");
        end else begin
            $fatal(1, "SAR controller mismatch count=%0d", errors);
        end
        $finish;
    end
endmodule
