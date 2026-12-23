// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors
// Exercise the documented tc_sram port contract using the functional IHP model.
`timescale 1ns/1ps
module tb;
    reg clk, request, write;
    reg [13:0] address;
    reg [31:0] data;
    reg [3:0] lanes;
    wire [31:0] result;

    tc_sram #(.NumWords(16384)) dut (
        .clk_i(clk), .rst_ni(1'b1), .req_i(request), .we_i(write),
        .addr_i(address), .wdata_i(data), .be_i(lanes), .rdata_o(result)
    );

    task automatic cycle;
        input enable, store;
        input [13:0] word;
        input [31:0] value;
        input [3:0] mask;
        begin
            request = enable;
            write = store;
            address = word;
            data = value;
            lanes = mask;
            #5 clk = 1;
            #5 clk = 0;
        end
    endtask

    task automatic check_word;
        input [13:0] word;
        input [31:0] expected;
        begin
            cycle(1, 0, word, 0, 0);
            if (result !== expected)
                $fatal(1, "word %0d expected %h received %h", word, expected, result);
        end
    endtask

    integer bank, mask, byte_index;
    reg [31:0] reference_word;
    initial begin
        clk = 0;
        // Write the same row of every macro before reading any of them.
        // A shared or truncated bank select must change at least one result.
        for (bank = 0; bank < 16; bank = bank + 1)
            cycle(1, 1, {bank[3:0], 10'd5}, 32'h51a70000 + bank, 4'hf);
        for (bank = 15; bank >= 0; bank = bank - 1)
            check_word({bank[3:0], 10'd5}, 32'h51a70000 + bank);

        // A disabled request must leave the last address intact.
        cycle(1, 1, 14'h3fff, 32'hdeadbeef, 4'hf);
        cycle(0, 1, 14'h3fff, 0, 4'hf);
        check_word(14'h3fff, 32'hdeadbeef);

        // Each candidate write would change every bit. Only selected bytes
        // may change, including the no-op mask and the full-word mask.
        reference_word = 32'h1b3d5f79;
        cycle(1, 1, 7, reference_word, 4'hf);
        for (mask = 0; mask < 16; mask = mask + 1) begin
            cycle(1, 1, 7, ~reference_word, mask[3:0]);
            for (byte_index = 0; byte_index < 4; byte_index = byte_index + 1)
                if (mask[byte_index])
                    reference_word[8*byte_index +: 8] = ~reference_word[8*byte_index +: 8];
            check_word(7, reference_word);
        end
        check_word(5, 32'h51a70000);
        $display("PASS tc_sram banks=16 masks=16 disabled_write=1");
        $finish;
    end
endmodule
