// SPDX-License-Identifier: Apache-2.0
module counter(input wire clk, input wire rst_n, output wire tick);
    reg [23:0] count;
    always @(posedge clk) begin
        if (!rst_n)
            count <= 24'd0;
        else
            count <= count + 24'd1;
    end
    assign tick = count[23];
endmodule
