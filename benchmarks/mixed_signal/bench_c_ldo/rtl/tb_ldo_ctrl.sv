// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

`timescale 1ns/1ps

module tb_ldo_ctrl;
    reg        clk;
    reg        rst_n;
    reg        vout_low;
    wire [5:0] trim_code;

    ldo_ctrl dut (
        .clk       (clk),
        .rst_n     (rst_n),
        .vout_low  (vout_low),
        .trim_code (trim_code)
    );

    integer i;
    initial begin
        clk = 1'b0;
        forever #5 clk = ~clk;
    end

    initial begin
        rst_n    = 1'b0;
        vout_low = 1'b0;
        #12;
        if (trim_code !== 6'd16) $fatal(1, "reset code expected 16, got %0d", trim_code);
        rst_n = 1'b1;

        // Ramp up to saturation (63)
        vout_low = 1'b1;
        for (i = 0; i < 60; i = i + 1) @(posedge clk);
        #1;
        if (trim_code !== 6'd63) $fatal(1, "saturation high expected 63, got %0d", trim_code);

        // Ramp down to saturation (0)
        vout_low = 1'b0;
        for (i = 0; i < 70; i = i + 1) @(posedge clk);
        #1;
        if (trim_code !== 6'd0) $fatal(1, "saturation low expected 0, got %0d", trim_code);

        $display("PASS ldo_ctrl saturation verified");
        $finish;
    end
endmodule
