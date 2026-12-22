# SPDX-License-Identifier: Apache-2.0
create_clock -name design_clock -period 10 [get_ports {clk}]
set_input_delay -clock design_clock 1 [get_ports {rst_n}]
set_output_delay -clock design_clock 1 [get_ports {tick}]
set_propagated_clock [get_clocks design_clock]
set_max_fanout 16 [current_design]
set_max_transition 1.0 [current_design]
set_max_capacitance 0.1 [current_design]
