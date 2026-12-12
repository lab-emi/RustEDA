// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// Blackbox interface for the analog SAR comparator + 8-bit CDAC macro (`sar_analog`).
// Replaced by Tier 0/1 virtual abstract during planning and Tier 3 signoff macro at tapeout.
(* blackbox *)
module sar_analog (
    input  logic [7:0] dac_code,
    input  logic       sample_en,
    input  logic       cmp_clk,
    input  logic       vin,
    input  logic       vref,
    output logic       comp_out
);
endmodule

// Mixed-signal 8-bit SAR ADC top-level integrating synthesized `sar_ctrl` with `sar_analog`.
module sar_adc_top (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       start,
    input  logic       vin,
    input  logic       vref,
    output logic [7:0] dout,
    output logic       eoc
);
    logic       sample_en;
    logic       cmp_clk;
    logic       comp_out;
    logic [7:0] dac_code;

    sar_ctrl u_ctrl (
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

    sar_analog u_analog (
        .dac_code  (dac_code),
        .sample_en (sample_en),
        .cmp_clk   (cmp_clk),
        .vin       (vin),
        .vref      (vref),
        .comp_out  (comp_out)
    );
endmodule
