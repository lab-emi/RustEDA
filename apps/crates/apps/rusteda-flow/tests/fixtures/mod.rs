// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

// Match the normal 100 ns fixture clock and the synthetic DRC fixture's fanout budget.
pub const CLOCKED_SDC: &str = "\
    create_clock -name design_clock -period 100 [get_ports {clk}]\n\
    set_input_delay -clock design_clock 10 [all_inputs]\n\
    set_output_delay -clock design_clock 10 [all_outputs]\n\
    set_propagated_clock [get_clocks design_clock]\n\
    set_max_fanout 16 [current_design]\n";
