// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

`timescale 1ns/1ps

module tb_rc_schmitt_fsm;
    reg        rst_n;
    reg        schmitt_in;
    wire       fb_drive;
    wire [3:0] cycle_count;

    rc_schmitt_fsm dut (
        .rst_n       (rst_n),
        .schmitt_in  (schmitt_in),
        .fb_drive    (fb_drive),
        .cycle_count (cycle_count)
    );

    integer k;
    initial begin
        rst_n      = 1'b0;
        schmitt_in = 1'b0;
        #5;
        if (fb_drive !== 1'b0 || cycle_count !== 4'd0)
            $fatal(1, "reset state invalid: fb=%b cnt=%0d", fb_drive, cycle_count);
        rst_n = 1'b1;
        #1;
        if (fb_drive !== 1'b1)
            $fatal(1, "expected fb_drive=1 when schmitt_in=0");
        for (k = 1; k <= 5; k = k + 1) begin
            #10 schmitt_in = 1'b1;
            #1;
            if (fb_drive !== 1'b0 || cycle_count !== k[3:0])
                $fatal(1, "edge %0d failed: fb=%b cnt=%0d", k, fb_drive, cycle_count);
            #10 schmitt_in = 1'b0;
            #1;
            if (fb_drive !== 1'b1)
                $fatal(1, "falling edge %0d failed: fb=%b", k, fb_drive);
        end
        $display("PASS rc_schmitt_fsm 5 cycles verified");
        $finish;
    end
endmodule
