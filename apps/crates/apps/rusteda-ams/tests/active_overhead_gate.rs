// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Phase 4 & Phase 9 active coordination overhead gate (`<= 20%`) for `rusteda-ams`.
//!
//! Compares lock-step `RustSpice` + `RustSim` co-simulation with active periodic D2A + A2D
//! bridge transitions against the sum of uncoupled standalone `RustSpice` and `RustSim`
//! runtimes on the exact same analog circuit, digital module, and time horizon.

#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use rustc_hash::FxHashMap;
use rusteda_ams::{
    AMS_RUN_SCHEMA, AmsRunConfig, AnalogConfig, BridgeKindSpec, BridgeSpec, ClockSpec,
    DigitalConfig, PowerDomainConfig, RunOverrides, StimulusEvent, UnknownDriveMode, run_cosim,
};
use rustsim_engine::{ResourceLimits as SimLimits, RunOptions, compile as compile_digital};
use rustsim_ir::Library;
use rustsim_ir::verilog::{Design, Reader};
use rustsim_sdf::Corner;
use rustspice_backend_cpu::CpuSimdBackend;
use rustspice_core::{compile_netlist, parse_netlist};
use rustspice_solver::{
    AdaptiveSparseSolver, NonlinearSolver, NrOptions, TranOptions, TranSpec, TransientSolver,
};
use tempfile::tempdir;

#[test]
fn active_coordination_overhead_within_20_percent_gate() {
    let tmp = tempdir().expect("tempdir");

    // Standalone analog deck: exact same 6-stage RC + nonlinear diode protection load driven by an
    // equivalent 1 us period square wave through the same 100-ohm drive impedance.
    let analog_standalone_deck = "\
* Active overhead standalone analog baseline
.model dclamp D(IS=1e-14 N=1.0 RS=10)
Vdd vdd 0 DC 1.2
Vss vss 0 DC 0.0
Vdrv drv 0 PULSE(0 1.2 500n 1p 1p 499.999n 1u)
Rdrv drv n0 100
C0 n0 0 10p
R1 n0 n1 200
C1 n1 0 10p
D1 vss n1 dclamp
D2 n1 vdd dclamp
R2 n1 n2 200
C2 n2 0 10p
R3 n2 n3 200
C3 n3 0 10p
R4 n3 n4 200
C4 n4 0 10p
R5 n4 out 200
C5 out 0 10p
.end
";

    // Coupled analog deck: identical 6-stage RC + diode load driven through a rail-referenced D2A
    // bridge (`R__d2a_hi` / `R__d2a_lo`, 100 ohm active drive) with `out` sensed by an A2D bridge.
    let analog_coupled_deck = "\
* Active overhead coupled analog partition
.model dclamp D(IS=1e-14 N=1.0 RS=10)
Vdd vdd 0 DC 1.2
Vss vss 0 DC 0.0
R__d2a_hi n0 vdd 1e9
R__d2a_lo n0 vss 100
C0 n0 0 10p
R1 n0 n1 200
C1 n1 0 10p
D1 vss n1 dclamp
D2 n1 vdd dclamp
R2 n1 n2 200
C2 n2 0 10p
R3 n2 n3 200
C3 n3 0 10p
R4 n3 n4 200
C4 n4 0 10p
R5 n4 out 200
C5 out 0 10p
.end
";

    // Active digital controller toggling `drv_out` every 500 ns and counting A2D feedback edges.
    let digital_sv = "\
`timescale 1ns/1ps
module active_ctrl(
    input wire clk,
    input wire rst_n,
    input wire sense_in,
    output reg drv_out,
    output reg [15:0] sense_cnt
);
    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            drv_out <= 1'b0;
            sense_cnt <= 16'd0;
        end else begin
            drv_out <= ~drv_out;
            if (sense_in) sense_cnt <= sense_cnt + 16'd1;
        end
    end
endmodule
";

    // Standalone digital testbench with the same 500 ns clock over 500 us (1,000 cycles).
    let digital_standalone_sv = "\
`timescale 1ns/1ps
module active_ctrl_tb;
    reg clk = 1'b0;
    reg rst_n = 1'b0;
    reg sense_in = 1'b0;
    reg drv_out = 1'b0;
    reg [15:0] sense_cnt = 16'd0;
    integer i;
    initial begin
        #10 rst_n = 1'b1;
        for (i = 0; i < 1000; i = i + 1) begin
            #250 clk = 1'b1;
            drv_out = ~drv_out;
            sense_in = drv_out;
            if (sense_in) sense_cnt = sense_cnt + 16'd1;
            #250 clk = 1'b0;
        end
        $finish;
    end
endmodule
";

    fs::write(tmp.path().join("active.sp"), analog_coupled_deck).unwrap();
    fs::write(tmp.path().join("active.sv"), digital_sv).unwrap();

    let stop_s = 500e-6_f64;
    let stop_fs = 500_000_000_000_u64;

    // 1. Standalone RustSpice baseline (median of 5 runs).
    let mut analog_ms = Vec::with_capacity(5);
    let mut standalone_steps = 0usize;
    for _ in 0..5 {
        let t0 = Instant::now();
        let netlist = parse_netlist(analog_standalone_deck).unwrap();
        let mut topo = compile_netlist(&netlist).unwrap();
        let backend = CpuSimdBackend::new();
        let mut lin = AdaptiveSparseSolver::compile(&topo.jacobian).unwrap();
        let mut nr = NonlinearSolver::new(topo.soa.mna_dim, NrOptions::default());
        let mut tr = TransientSolver::new(TranOptions {
            reltol: 1e-4,
            vntol: 1e-7,
            trtol: 3.0,
            ..TranOptions::default()
        });
        let spec = TranSpec {
            tstep: 10e-9,
            tstop: stop_s,
            tstart: 0.0,
            tmax: Some(10e-9),
            uic: false,
        };
        let ic = FxHashMap::default();
        let res = tr
            .solve_transient_spec(&mut topo, &backend, &mut lin, &mut nr, &spec, &ic)
            .unwrap();
        standalone_steps = res.accepted_steps;
        analog_ms.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    analog_ms.sort_by(f64::total_cmp);
    let analog_med = analog_ms[2];

    // 2. Standalone RustSim baseline (median of 5 runs).
    let mut digital_ms = Vec::with_capacity(5);
    for _ in 0..5 {
        let t0 = Instant::now();
        let mut design = Design::default();
        Reader::default()
            .read(digital_standalone_sv, &mut design)
            .unwrap();
        let lib = Library::default();
        let mut sim = compile_digital(
            &design,
            &lib,
            "active_ctrl_tb",
            &[],
            Corner::Typ,
            SimLimits::default(),
        )
        .unwrap();
        let mut out = Vec::new();
        let run = sim.run(RunOptions {
            stimulus: &[],
            output: &mut out,
            trace: None,
            x_on_violation: true,
        });
        assert!(run.passed());
        digital_ms.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    digital_ms.sort_by(f64::total_cmp);
    let digital_med = digital_ms[2];

    // 3. Coupled lock-step run_cosim (median of 5 runs).
    let coupled_cfg = AmsRunConfig {
        schema: AMS_RUN_SCHEMA.to_string(),
        name: "active_overhead".to_string(),
        stop_time_fs: stop_fs,
        tstep_s: 10e-9,
        tmax_s: Some(10e-9),
        crossing_tol_fs: 1000,
        max_delta_cycles: 64,
        threads: Some(1),
        analog: AnalogConfig {
            netlist: PathBuf::from("active.sp"),
            pdk: None,
            corner: None,
            extracted_view: false,
            includes: Vec::new(),
            osdi: Vec::new(),
            params: BTreeMap::new(),
            uic: false,
            reltol: Some(1e-4),
            vntol: Some(1e-7),
            trtol: Some(3.0),
            method: None,
        },
        digital: DigitalConfig {
            top: "active_ctrl".to_string(),
            sources: vec![PathBuf::from("active.sv")],
            libs: Vec::new(),
            includes: Vec::new(),
            defines: BTreeMap::new(),
            sdf: None,
            sdf_scope: None,
            sdf_corner: None,
            clock: Some(ClockSpec {
                signal: "clk".to_string(),
                period_fs: 500_000_000, // 500 ns (1 us square wave)
                high_fs: 250_000_000,
                start_fs: 0,
                initial_high: false,
            }),
            clocks: Vec::new(),
            stimulus: vec![
                StimulusEvent {
                    at_fs: 0,
                    signal: "rst_n".to_string(),
                    value: "0".to_string(),
                },
                StimulusEvent {
                    at_fs: 10_000_000,
                    signal: "rst_n".to_string(),
                    value: "1".to_string(),
                },
            ],
            vcd: None,
        },
        power_domains: BTreeMap::from([(
            "VDD".to_string(),
            PowerDomainConfig {
                supply_net: "vdd".to_string(),
                ground_net: "vss".to_string(),
                nominal_v: 1.2,
                collapsed_min_frac: 0.25,
            },
        )]),
        bridges: vec![
            BridgeSpec {
                bridge_id: "d2a_drv".to_string(),
                kind: BridgeKindSpec::D2a,
                domain_id: "VDD".to_string(),
                analog_net: "n0".to_string(),
                digital_port: "drv_out".to_string(),
                bit_index: None,
                v_hi_frac: 0.6,
                v_lo_frac: 0.4,
                t_delay_fs: 0,
                r_hi_resistor: Some("R__d2a_hi".to_string()),
                r_lo_resistor: Some("R__d2a_lo".to_string()),
                r_on_ohm: 100.0,
                r_off_ohm: 1e9,
                tr_fs: 0,
                tf_fs: 0,
                x_mode: UnknownDriveMode::HighZ,
            },
            BridgeSpec {
                bridge_id: "a2d_sense".to_string(),
                kind: BridgeKindSpec::A2d,
                domain_id: "VDD".to_string(),
                analog_net: "out".to_string(),
                digital_port: "sense_in".to_string(),
                bit_index: None,
                v_hi_frac: 0.6,
                v_lo_frac: 0.4,
                t_delay_fs: 0,
                r_hi_resistor: None,
                r_lo_resistor: None,
                r_on_ohm: 100.0,
                r_off_ohm: 1e9,
                tr_fs: 0,
                tf_fs: 0,
                x_mode: UnknownDriveMode::HighZ,
            },
        ],
        record_signals: vec!["drv_out".to_string(), "sense_cnt".to_string()],
    };

    let mut cosim_ms = Vec::with_capacity(5);
    let mut last_stats = None;
    for _ in 0..5 {
        let t0 = Instant::now();
        let res = run_cosim(&coupled_cfg, tmp.path(), None, &RunOverrides::default()).unwrap();
        cosim_ms.push(t0.elapsed().as_secs_f64() * 1e3);
        last_stats = Some(res.dataset.stats);
    }
    cosim_ms.sort_by(f64::total_cmp);
    let cosim_med = cosim_ms[2];
    let stats = last_stats.unwrap();

    let baseline_sum = analog_med + digital_med;
    let active_overhead_pct = ((cosim_med - baseline_sum) / baseline_sum.max(1e-6)) * 100.0;
    eprintln!(
        "[Active Overhead] analog={analog_med:.3} ms ({standalone_steps} steps) + digital={digital_med:.3} ms = {baseline_sum:.3} ms, \
         lockstep={cosim_med:.3} ms ({} steps, {} refinements), overhead={active_overhead_pct:.2}%, \
         crossings={}, bridge_transitions={}, digital_events={}",
        stats.accepted_steps,
        stats.crossing_refinements,
        stats.crossing_count,
        stats.bridge_transitions,
        stats.digital_events
    );
    assert!(
        stats.crossing_count >= 900,
        "expected >= 900 active A2D crossings, got {}",
        stats.crossing_count
    );
    assert!(
        stats.bridge_transitions >= 950,
        "expected >= 950 active D2A transitions, got {}",
        stats.bridge_transitions
    );
    if !cfg!(debug_assertions) {
        assert!(
            active_overhead_pct <= 20.0,
            "active coordination overhead {active_overhead_pct:.2}% ({cosim_med:.3} ms vs {baseline_sum:.3} ms) exceeded 20%"
        );
    }
}
