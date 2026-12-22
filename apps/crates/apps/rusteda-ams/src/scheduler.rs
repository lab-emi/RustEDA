// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Conservative 1 fs integer master scheduler orchestrating lock-step `TransientSession`
//! (`RustSpice`) and `DigitalSession` (`RustSim`) execution with safeguarded Illinois +
//! bisection crossing localization and bounded delta-cycle deadlock detection.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::time::Instant;

use rustc_hash::FxHashMap;
use rustsim_engine::{DigitalChange, DriverHandle, PortHandle, Trace};
use rustsim_ir::{Bit, Value};
use rustspice_backend_cpu::CpuSimdBackend;
use rustspice_solver::{
    AdaptiveSparseSolver, NonlinearSolver, NrOptions, TranSpec, TransientSession,
};

use crate::bridges::{
    A2dRuntime, BidirRuntime, BridgeDiagnostic, BridgeEvent, D2aRuntime, DomainRuntime, bit_char,
    extract_bit, lane_for_bit_index, single_lane_drive,
};
use crate::config::{
    AmsError, AmsRunConfig, BridgeKindSpec, ClockSpec, RunOverrides, resolve_path,
};
use crate::crossing::{
    advance_due_ramps, check_supply_collapse, detect_any_crossing, earliest_ramp_corner,
    fire_triggered_crossings, localize_earliest_crossing, max_armed_residual_accepted,
    max_armed_residual_trial, reconcile_delta_at_tick, record_digital_changes,
};
use crate::dataset::{
    AnalogRecorder, CoSimStats, DigitalTraceDoc, MIXED_DATASET_SCHEMA, MixedDatasetDoc,
    write_binary_raw,
};
use crate::loader::{
    build_tran_options, load_analog_topology, load_digital_simulation, parse_digital_value,
};

const FS_PER_SEC: f64 = 1.0e15;
const SEC_PER_FS: f64 = 1.0e-15;

#[inline]
pub(crate) fn fs_to_s(fs: u64) -> f64 {
    (fs as f64) * SEC_PER_FS
}

#[inline]
pub(crate) fn s_to_fs_ceil(t_s: f64) -> u64 {
    if !t_s.is_finite() || t_s <= 0.0 {
        0
    } else {
        (t_s * FS_PER_SEC).ceil() as u64
    }
}

/// Complete output produced by [`run_cosim`].
#[derive(Clone, Debug)]
pub struct AmsRunOutput {
    pub dataset: MixedDatasetDoc,
    pub analog_times_s: Vec<f64>,
    pub analog_row_width: usize,
    pub analog_flat_values: Vec<f64>,
    pub analog_node_names: Vec<String>,
}

impl AmsRunOutput {
    /// Borrow accepted analog row `idx` as a contiguous slice of MNA unknowns.
    #[inline]
    pub fn analog_row(&self, idx: usize) -> Option<&[f64]> {
        if self.analog_row_width == 0 || idx >= self.analog_times_s.len() {
            return None;
        }
        let start = idx * self.analog_row_width;
        self.analog_flat_values
            .get(start..start + self.analog_row_width)
    }

    /// Borrow the final accepted analog row.
    #[inline]
    pub fn last_analog_row(&self) -> Option<&[f64]> {
        self.analog_times_s
            .len()
            .checked_sub(1)
            .and_then(|idx| self.analog_row(idx))
    }
}

/// Lazy periodic clock driver generating one future edge at a time (`O(1)` memory).
#[derive(Clone, Debug)]
struct ClockRuntime {
    pub(crate) driver: DriverHandle,
    period_fs: u64,
    high_fs: u64,
    scheduled_until_fs: u64,
    next_edge_fs: u64,
    next_level: bool,
}

/// Per-port aggregator so multiple single-bit A2D bridges targeting different lanes of a multi-bit
/// digital input port compose cleanly without clobbering sibling bits.
#[derive(Clone, Debug)]
pub(crate) struct A2dPortDrive {
    pub(crate) driver: DriverHandle,
    width: usize,
    bits: Vec<Bit>,
    // Only delivered lanes belong in bits. A later crossing may arrive sooner.
    pub(crate) pending: BTreeMap<(u64, usize), Bit>,
    pub(crate) dirty: bool,
}

impl A2dPortDrive {
    fn new(port: PortHandle, driver: DriverHandle) -> Self {
        Self {
            driver,
            width: port.width,
            bits: vec![Bit::Z; port.width],
            pending: BTreeMap::new(),
            dirty: false,
        }
    }

    pub(crate) fn set_lane(&mut self, lane: usize, bit: Bit) {
        if self.bits[lane] != bit {
            self.bits[lane] = bit;
            self.dirty = true;
        }
    }

    pub(crate) fn to_value(&self) -> Value {
        if self.width == 1 {
            return Value::scalar(self.bits[0]);
        }
        let mut val = Value::fill(self.width, Bit::Z);
        for (lane, &bit) in self.bits.iter().enumerate() {
            val.set_bit(lane, bit);
        }
        val
    }
}

/// Run a complete lock-step mixed-signal co-simulation from `config`, writing `analog.raw`
/// (if enabled) and `mixed_dataset.json` into `out_dir` when provided.
pub fn run_cosim(
    config: &AmsRunConfig,
    config_dir: &Path,
    out_dir: Option<&Path>,
    overrides: &RunOverrides,
) -> Result<AmsRunOutput, AmsError> {
    let t_wall_start = Instant::now();
    config.validate()?;

    let stop_time_fs = overrides.stop_time_fs.unwrap_or(config.stop_time_fs);
    let crossing_tol_fs = overrides.crossing_tol_fs.unwrap_or(config.crossing_tol_fs);
    let threads = overrides.threads.or(config.threads).unwrap_or(1);

    // 1. Load and compile digital partition (`RustSim`).
    let mut digital_sim = load_digital_simulation(config, config_dir, threads)?;

    // 2. Load and compile analog partition (`RustSpice`), applying `.param` overrides.
    let (netlist_path, mut topo) = load_analog_topology(config, config_dir, overrides)?;
    let _ = &netlist_path;

    // 3. Configure optional VCD output path.
    let vcd_rel_and_abs = overrides
        .vcd_override
        .clone()
        .or_else(|| config.digital.vcd.clone())
        .map(|p| {
            let abs = if let Some(od) = out_dir {
                if p.is_absolute() {
                    p.clone()
                } else {
                    od.join(&p)
                }
            } else {
                resolve_path(config_dir, &p)
            };
            (p.to_string_lossy().into_owned(), abs)
        });
    let mut vcd_writer: Option<BufWriter<File>> = if let Some((_, ref abs)) = vcd_rel_and_abs {
        if let Some(parent) = abs.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| {
                AmsError::io(format!("cannot create VCD dir `{}`: {e}", parent.display()))
            })?;
        }
        let f = File::create(abs)
            .map_err(|e| AmsError::io(format!("cannot create VCD `{}`: {e}", abs.display())))?;
        Some(BufWriter::with_capacity(64 << 10, f))
    } else {
        None
    };

    let mut digital_stdout = Vec::<u8>::new();
    let trace_opt = vcd_writer.as_mut().map(|w| Trace {
        writer: w as &mut dyn std::io::Write,
        scopes: Vec::new(),
        depth: 0,
    });
    let mut digital = digital_sim
        .session(&mut digital_stdout, trace_opt, true)
        .map_err(|e| AmsError::digital(e.to_string()))?;

    // 4. Bind recorded digital signals in deterministic sorted order.
    let mut recorded_names: BTreeSet<String> = if config.record_signals.is_empty() {
        digital.signal_names().into_iter().collect()
    } else {
        config.record_signals.iter().cloned().collect()
    };
    for b in &config.bridges {
        recorded_names.insert(b.digital_port.clone());
    }
    let mut recorded_ports: BTreeMap<usize, (String, PortHandle)> = BTreeMap::new();
    let mut digital_traces: BTreeMap<String, DigitalTraceDoc> = BTreeMap::new();
    for sig_name in &recorded_names {
        if let Ok(port) = digital.bind_port(sig_name) {
            recorded_ports.insert(port.signal_id, (sig_name.clone(), port));
            digital_traces.insert(
                sig_name.clone(),
                DigitalTraceDoc {
                    name: sig_name.clone(),
                    width: port.width,
                    left: port.left,
                    right: port.right,
                    signed: port.signed,
                    transitions: Vec::new(),
                },
            );
        }
    }

    // 5. Register stimulus & clock drivers BEFORE `initialize()`, then run `initialize(&[])` so
    //    `always_ff` processes register their `@(posedge clk or negedge rst_n)` waiters first,
    //    and THEN schedule `t = 0` (and future) stimulus/clock drives so `x -> 0` triggers `negedge rst_n`.
    let mut stim_drivers: BTreeMap<String, (PortHandle, DriverHandle)> = BTreeMap::new();
    let mut pending_stim: Vec<(u64, DriverHandle, Value)> = Vec::new();
    for ev in &config.digital.stimulus {
        let (port, drv) = match stim_drivers.get(&ev.signal) {
            Some(&pair) => pair,
            None => {
                let port = digital.bind_port(&ev.signal).map_err(|e| {
                    AmsError::digital(format!("stimulus signal `{}`: {e}", ev.signal))
                })?;
                let drv = digital.register_driver(port).map_err(|e| {
                    AmsError::digital(format!("stimulus driver `{}`: {e}", ev.signal))
                })?;
                stim_drivers.insert(ev.signal.clone(), (port, drv));
                (port, drv)
            }
        };
        if ev.at_fs <= stop_time_fs {
            let val = parse_digital_value(&ev.value, port.width)?;
            pending_stim.push((ev.at_fs, drv, val));
        }
    }

    // 6. Register lazy periodic clock generators.
    let mut clock_specs: Vec<&ClockSpec> = Vec::new();
    if let Some(ref c) = config.digital.clock {
        clock_specs.push(c);
    }
    for c in &config.digital.clocks {
        clock_specs.push(c);
    }
    let mut clocks: Vec<ClockRuntime> = Vec::with_capacity(clock_specs.len());
    let mut pending_clock_init: Vec<(DriverHandle, Bit)> = Vec::with_capacity(clock_specs.len());
    for c in clock_specs {
        if c.period_fs == 0 || c.high_fs == 0 || c.high_fs >= c.period_fs {
            return Err(AmsError::invalid_input(format!(
                "clock `{}` requires 0 < high_fs < period_fs",
                c.signal
            )));
        }
        let port = digital
            .bind_port(&c.signal)
            .map_err(|e| AmsError::digital(format!("clock signal `{}`: {e}", c.signal)))?;
        let driver = digital
            .register_driver(port)
            .map_err(|e| AmsError::digital(format!("clock driver `{}`: {e}", c.signal)))?;
        let init_bit = if c.initial_high { Bit::One } else { Bit::Zero };
        pending_clock_init.push((driver, init_bit));
        let first_edge_fs = if c.start_fs == 0 {
            if c.initial_high {
                c.high_fs
            } else {
                c.period_fs - c.high_fs
            }
        } else {
            c.start_fs
        };
        clocks.push(ClockRuntime {
            driver,
            period_fs: c.period_fs,
            high_fs: c.high_fs,
            scheduled_until_fs: 0,
            next_edge_fs: first_edge_fs,
            next_level: !c.initial_high,
        });
    }

    // 7. Bind bridge digital ports & drivers BEFORE digital.initialize(&[]) so t=0 values resolve.
    // Sort bridges by bridge_id for strict cross-thread determinism.
    let mut sorted_bridges = config.bridges.clone();
    sorted_bridges.sort_by(|a, b| a.bridge_id.cmp(&b.bridge_id));

    let mut a2d_port_drives: BTreeMap<usize, A2dPortDrive> = BTreeMap::new();
    let mut domain_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut domains: Vec<DomainRuntime> = Vec::with_capacity(config.power_domains.len());
    for (dom_id, dom_cfg) in &config.power_domains {
        let supply_node = topo
            .soa
            .find_node(&dom_cfg.supply_net)
            .map(rustspice_solver::NodeHandle)
            .ok_or_else(|| {
                AmsError::analog(format!(
                    "power domain `{dom_id}` supply net `{}` not found in analog netlist",
                    dom_cfg.supply_net
                ))
            })?;
        let ground_node = topo
            .soa
            .find_node(&dom_cfg.ground_net)
            .map(rustspice_solver::NodeHandle)
            .ok_or_else(|| {
                AmsError::analog(format!(
                    "power domain `{dom_id}` ground net `{}` not found in analog netlist",
                    dom_cfg.ground_net
                ))
            })?;
        let idx = domains.len();
        domain_index.insert(dom_id.clone(), idx);
        domains.push(DomainRuntime {
            id: dom_id.clone(),
            supply_node,
            ground_node,
            nominal_v: dom_cfg.nominal_v,
            collapsed_min_v: dom_cfg.nominal_v * dom_cfg.collapsed_min_frac,
            was_collapsed: false,
        });
    }

    let mut a2ds: Vec<A2dRuntime> = Vec::new();
    let mut d2as: Vec<D2aRuntime> = Vec::new();
    let mut bidirs: Vec<BidirRuntime> = Vec::new();

    for spec in &sorted_bridges {
        let domain_idx = *domain_index.get(&spec.domain_id).ok_or_else(|| {
            AmsError::invalid_input(format!("unknown domain `{}`", spec.domain_id))
        })?;
        let analog_node = topo
            .soa
            .find_node(&spec.analog_net)
            .map(rustspice_solver::NodeHandle)
            .ok_or_else(|| {
                AmsError::analog(format!(
                    "bridge `{}` analog net `{}` not found in analog netlist",
                    spec.bridge_id, spec.analog_net
                ))
            })?;
        let digital_port = digital.bind_port(&spec.digital_port).map_err(|e| {
            AmsError::digital(format!(
                "bridge `{}` digital port `{}`: {e}",
                spec.bridge_id, spec.digital_port
            ))
        })?;
        let lane = lane_for_bit_index(digital_port, spec.bit_index, &spec.bridge_id)?;

        match spec.kind {
            BridgeKindSpec::A2d => {
                let digital_driver =
                    if let Some(entry) = a2d_port_drives.get(&digital_port.signal_id) {
                        entry.driver
                    } else {
                        let drv = digital.register_driver(digital_port).map_err(|e| {
                            AmsError::digital(format!(
                                "bridge `{}` register A2D driver: {e}",
                                spec.bridge_id
                            ))
                        })?;
                        a2d_port_drives
                            .insert(digital_port.signal_id, A2dPortDrive::new(digital_port, drv));
                        drv
                    };
                a2ds.push(A2dRuntime {
                    bridge_id: spec.bridge_id.clone(),
                    domain_idx,
                    analog_node,
                    digital_port,
                    digital_driver,
                    lane,
                    v_hi_frac: spec.v_hi_frac,
                    v_lo_frac: spec.v_lo_frac,
                    t_delay_fs: spec.t_delay_fs,
                    state: Bit::Zero,
                });
            }
            BridgeKindSpec::D2a => {
                let r_hi_name = spec.r_hi_resistor.as_deref().unwrap();
                let r_lo_name = spec.r_lo_resistor.as_deref().unwrap();
                let r_hi = topo
                    .soa
                    .find_resistor(r_hi_name)
                    .map(rustspice_solver::ResistorHandle)
                    .ok_or_else(|| {
                        AmsError::analog(format!(
                            "bridge `{}` r_hi_resistor `{r_hi_name}` not found in analog netlist",
                            spec.bridge_id
                        ))
                    })?;
                let r_lo = topo
                    .soa
                    .find_resistor(r_lo_name)
                    .map(rustspice_solver::ResistorHandle)
                    .ok_or_else(|| {
                        AmsError::analog(format!(
                            "bridge `{}` r_lo_resistor `{r_lo_name}` not found in analog netlist",
                            spec.bridge_id
                        ))
                    })?;
                d2as.push(D2aRuntime {
                    bridge_id: spec.bridge_id.clone(),
                    domain_idx,
                    digital_port,
                    lane,
                    analog_node,
                    r_hi,
                    r_lo,
                    g_on: 1.0 / spec.r_on_ohm,
                    g_off: 1.0 / spec.r_off_ohm,
                    tr_fs: spec.tr_fs,
                    tf_fs: spec.tf_fs,
                    x_mode: spec.x_mode,
                    driven_bit: Bit::Z,
                    current_s: 0.5,
                    is_high_z: true,
                    drive_changed_fs: 0,
                    active_ramp: None,
                });
            }
            BridgeKindSpec::Bidir => {
                let r_hi_name = spec.r_hi_resistor.as_deref().unwrap();
                let r_lo_name = spec.r_lo_resistor.as_deref().unwrap();
                let r_hi = topo
                    .soa
                    .find_resistor(r_hi_name)
                    .map(rustspice_solver::ResistorHandle)
                    .ok_or_else(|| {
                        AmsError::analog(format!(
                            "bridge `{}` r_hi_resistor `{r_hi_name}` not found in analog netlist",
                            spec.bridge_id
                        ))
                    })?;
                let r_lo = topo
                    .soa
                    .find_resistor(r_lo_name)
                    .map(rustspice_solver::ResistorHandle)
                    .ok_or_else(|| {
                        AmsError::analog(format!(
                            "bridge `{}` r_lo_resistor `{r_lo_name}` not found in analog netlist",
                            spec.bridge_id
                        ))
                    })?;
                let digital_driver = digital.register_driver(digital_port).map_err(|e| {
                    AmsError::digital(format!(
                        "bridge `{}` register Bidir driver: {e}",
                        spec.bridge_id
                    ))
                })?;
                bidirs.push(BidirRuntime {
                    d2a: D2aRuntime {
                        bridge_id: spec.bridge_id.clone(),
                        domain_idx,
                        digital_port,
                        lane,
                        analog_node,
                        r_hi,
                        r_lo,
                        g_on: 1.0 / spec.r_on_ohm,
                        g_off: 1.0 / spec.r_off_ohm,
                        tr_fs: spec.tr_fs,
                        tf_fs: spec.tf_fs,
                        x_mode: spec.x_mode,
                        driven_bit: Bit::Z,
                        current_s: 0.5,
                        is_high_z: true,
                        drive_changed_fs: 0,
                        active_ramp: None,
                    },
                    a2d: A2dRuntime {
                        bridge_id: spec.bridge_id.clone(),
                        domain_idx,
                        analog_node,
                        digital_port,
                        digital_driver,
                        lane,
                        v_hi_frac: spec.v_hi_frac,
                        v_lo_frac: spec.v_lo_frac,
                        t_delay_fs: spec.t_delay_fs,
                        state: Bit::Z,
                    },
                    last_contention_fs: None,
                });
            }
        }
    }

    // 8. Initialize DigitalSession at t = 0 fs so `always_ff` processes register their waiters,
    //    then schedule initial clock & stimulus drives and settle t = 0 fs cleanly.
    let mut stats = CoSimStats::default();
    let init_rep = digital
        .initialize(&[])
        .map_err(|e| AmsError::digital(e.to_string()))?;
    stats.digital_events = stats
        .digital_events
        .saturating_add(init_rep.events_processed);

    for (drv, init_bit) in pending_clock_init {
        digital
            .schedule_drive(0, drv, Value::scalar(init_bit))
            .map_err(|e| AmsError::digital(e.to_string()))?;
    }
    for rt in &mut clocks {
        if rt.next_edge_fs <= stop_time_fs {
            let level = if rt.next_level { Bit::One } else { Bit::Zero };
            digital
                .schedule_drive(rt.next_edge_fs, rt.driver, Value::scalar(level))
                .map_err(|e| AmsError::digital(e.to_string()))?;
            rt.scheduled_until_fs = rt.next_edge_fs;
            let step = if rt.next_level {
                rt.high_fs
            } else {
                rt.period_fs - rt.high_fs
            };
            rt.next_edge_fs = rt.next_edge_fs.saturating_add(step);
            rt.next_level = !rt.next_level;
        }
    }
    for (at_fs, drv, val) in pending_stim {
        digital
            .schedule_drive(at_fs, drv, val)
            .map_err(|e| AmsError::digital(e.to_string()))?;
    }
    let settle0 = digital
        .settle_at(0)
        .map_err(|e| AmsError::digital(e.to_string()))?;
    stats.digital_events = stats
        .digital_events
        .saturating_add(settle0.events_processed);

    let mut diagnostics: Vec<BridgeDiagnostic> = Vec::new();
    let mut bridge_events: Vec<BridgeEvent> = Vec::new();
    let mut pending_changes: Vec<DigitalChange> = Vec::new();

    for d2a in &mut d2as {
        let bit = extract_bit(digital.sample(d2a.digital_port), d2a.lane);
        let (g_hi, g_lo, s_val, high_z) = d2a.conductances_for_bit(bit);
        d2a.driven_bit = bit;
        d2a.current_s = s_val;
        d2a.is_high_z = high_z;
        topo.soa
            .set_resistor_conductance(d2a.r_hi.0, g_hi)
            .map_err(|e| AmsError::analog(e.to_string()))?;
        topo.soa
            .set_resistor_conductance(d2a.r_lo.0, g_lo)
            .map_err(|e| AmsError::analog(e.to_string()))?;
    }
    for bidir in &mut bidirs {
        let dig_val =
            digital.sample_excluding_driver(bidir.d2a.digital_port, bidir.a2d.digital_driver);
        let bit = extract_bit(&dig_val, bidir.d2a.lane);
        let (g_hi, g_lo, s_val, high_z) = bidir.d2a.conductances_for_bit(bit);
        bidir.d2a.driven_bit = bit;
        bidir.d2a.current_s = s_val;
        bidir.d2a.is_high_z = high_z;
        topo.soa
            .set_resistor_conductance(bidir.d2a.r_hi.0, g_hi)
            .map_err(|e| AmsError::analog(e.to_string()))?;
        topo.soa
            .set_resistor_conductance(bidir.d2a.r_lo.0, g_lo)
            .map_err(|e| AmsError::analog(e.to_string()))?;
    }

    // 9. Open persistent TransientSession (`RustSpice`).
    let backend = CpuSimdBackend::new();
    {
        let dim = topo.soa.mna_dim;
        let mut init_rhs = vec![0.0_f64; dim];
        let init_x = vec![0.0_f64; dim];
        use rustspice_core::ComputeBackend;
        backend
            .evaluate_devices(&mut topo.soa, &init_x)
            .map_err(|e| AmsError::analog(e.to_string()))?;
        backend
            .stamp_jacobian(&topo.soa, &mut topo.jacobian, &mut init_rhs)
            .map_err(|e| AmsError::analog(e.to_string()))?;
    }
    let mut linear_solver = AdaptiveSparseSolver::compile(&topo.jacobian)
        .map_err(|e| AmsError::analog(e.to_string()))?;
    let mut nonlinear_solver = NonlinearSolver::new(topo.soa.mna_dim, NrOptions::default());
    let tran_opts = build_tran_options(config, crossing_tol_fs)?;
    let mut tran_solver = rustspice_solver::TransientSolver::new(tran_opts);
    let tran_spec = TranSpec {
        tstep: config.tstep_s,
        tstop: fs_to_s(stop_time_fs),
        tstart: 0.0,
        tmax: config.tmax_s,
        uic: config.analog.uic,
    };
    let ic = FxHashMap::default();
    let est_rows =
        ((tran_spec.tstop / tran_spec.tstep.max(1e-15)).ceil() as usize + 2).clamp(64, 512_000);
    let mut analog_recorder = AnalogRecorder::with_capacity(est_rows, topo.soa.mna_dim);

    let (analog_node_names, analog_vsrc_names, analog_vsrc_branches, final_tran_stats) = {
        let mut analog = TransientSession::new(
            &mut tran_solver,
            &mut topo,
            &backend,
            &mut linear_solver,
            &mut nonlinear_solver,
            &tran_spec,
            &ic,
            Some(&mut analog_recorder),
        )
        .map_err(|e| AmsError::analog(e.to_string()))?;

        // 10. Initialize A2D & Bidir sensor states from DC operating point at t = 0 and reconcile.
        for a2d in &mut a2ds {
            let dom = &domains[a2d.domain_idx];
            let v_in = analog.sample_accepted(a2d.analog_node);
            let v_dd = analog.sample_accepted(dom.supply_node);
            let v_ss = analog.sample_accepted(dom.ground_node);
            let bit = a2d.init_from_dc(v_in, v_dd, v_ss, dom);
            if let Some(port_drv) = a2d_port_drives.get_mut(&a2d.digital_port.signal_id) {
                port_drv.set_lane(a2d.lane, bit);
            }
        }
        for port_drv in a2d_port_drives.values_mut() {
            if port_drv.dirty {
                let val = port_drv.to_value();
                digital
                    .schedule_drive(0, port_drv.driver, val)
                    .map_err(|e| AmsError::digital(e.to_string()))?;
                port_drv.dirty = false;
            }
        }
        for bidir in &mut bidirs {
            let dom = &domains[bidir.a2d.domain_idx];
            let v_in = analog.sample_accepted(bidir.a2d.analog_node);
            let v_dd = analog.sample_accepted(dom.supply_node);
            let v_ss = analog.sample_accepted(dom.ground_node);
            let bit = bidir.a2d.init_from_dc(v_in, v_dd, v_ss, dom);
            let dig_val =
                digital.sample_excluding_driver(bidir.d2a.digital_port, bidir.a2d.digital_driver);
            let dig_drive = extract_bit(&dig_val, bidir.d2a.lane);
            let sense_bit = if matches!(dig_drive, Bit::Zero | Bit::One) {
                Bit::Z
            } else {
                bit
            };
            let val = single_lane_drive(bidir.a2d.digital_port.width, bidir.a2d.lane, sense_bit);
            digital
                .schedule_drive(0, bidir.a2d.digital_driver, val)
                .map_err(|e| AmsError::digital(e.to_string()))?;
        }

        reconcile_delta_at_tick(
            0,
            config.max_delta_cycles,
            &mut analog,
            &mut digital,
            &domains,
            &mut a2ds,
            &mut a2d_port_drives,
            &mut d2as,
            &mut bidirs,
            &mut diagnostics,
            &mut bridge_events,
            &mut pending_changes,
            &recorded_ports,
            &mut digital_traces,
            &mut stats,
        )?;

        // Record settled t=0 digital traces cleanly.
        digital.drain_changes(&mut pending_changes);
        record_digital_changes(&mut pending_changes, &recorded_ports, &mut digital_traces);
        for &(ref name, port) in recorded_ports.values() {
            if let Some(tr) = digital_traces.get_mut(name)
                && tr.transitions.is_empty()
            {
                tr.transitions
                    .push((0, digital.sample(port).binary_digits()));
            }
        }

        // 11. Main conservative 1 fs lock-step master scheduler loop.
        let mut master_fs: u64 = 0;
        let tol_s = (crossing_tol_fs as f64) * SEC_PER_FS;

        while master_fs < stop_time_fs && !digital.is_stopped() {
            // Compute tightest conservative barrier strictly ahead of master_fs.
            let next_dig_fs = digital.next_event_fs();
            let next_ramp_fs = earliest_ramp_corner(&d2as, &bidirs);
            let next_analog_bp_fs = analog
                .next_breakpoint_s()
                .map(s_to_fs_ceil)
                .filter(|&bp| bp > master_fs);

            let mut barrier_fs = stop_time_fs;
            for port in a2d_port_drives.values() {
                if let Some((&(delivery, _), _)) = port.pending.first_key_value() {
                    barrier_fs = barrier_fs.min(delivery);
                }
            }
            if let Some(t) = next_dig_fs {
                barrier_fs = barrier_fs.min(t);
            }
            if let Some(t) = next_ramp_fs {
                barrier_fs = barrier_fs.min(t);
            }
            if let Some(t) = next_analog_bp_fs {
                barrier_fs = barrier_fs.min(t);
            }

            if barrier_fs <= master_fs {
                barrier_fs = master_fs;
            }

            // Advance Analog continuously up to barrier_fs, rejecting & localizing any A2D/Bidir crossing.
            let mut reached_fs = barrier_fs;
            let barrier_s = fs_to_s(barrier_fs);
            if a2ds.is_empty() && bidirs.is_empty() {
                if analog.time_s() < barrier_s - 5.0e-16 {
                    analog
                        .advance_to_barrier(barrier_s)
                        .map_err(|e| AmsError::analog(e.to_string()))?;
                }
            } else {
                while analog.time_s() < barrier_s - 5.0e-16 {
                    let trial = analog
                        .propose_step(barrier_s)
                        .map_err(|e| AmsError::analog(e.to_string()))?;

                    // Check for supply collapse on any domain and threshold crossings across all A2D/Bidir bridges.
                    let crossing_detected = detect_any_crossing(&analog, &domains, &a2ds, &bidirs);
                    if !crossing_detected {
                        analog
                            .accept_trial()
                            .map_err(|e| AmsError::analog(e.to_string()))?;
                        check_supply_collapse(
                            analog.time_fs(),
                            &analog,
                            &mut domains,
                            &mut a2ds,
                            &mut a2d_port_drives,
                            &mut bidirs,
                            &mut digital,
                            &mut diagnostics,
                            &mut bridge_events,
                            &mut stats,
                        )?;
                        continue;
                    }

                    // Crossing inside (trial.t_prev_s, trial.t_next_s]: reject & localize root!
                    let t_prev = trial.t_prev_s;
                    let t_next = trial.t_next_s;
                    let f_lo_init = max_armed_residual_accepted(&analog, &domains, &a2ds, &bidirs);
                    let f_hi_init = max_armed_residual_trial(&analog, &domains, &a2ds, &bidirs);
                    analog.reject_trial();

                    let t_cross_fs = localize_earliest_crossing(
                        &mut analog,
                        &domains,
                        &a2ds,
                        &bidirs,
                        t_prev,
                        t_next,
                        f_lo_init,
                        f_hi_init,
                        tol_s,
                        master_fs,
                        barrier_fs,
                        &mut stats,
                    )?;

                    // Commit analog state cleanly at exact causal tick t_cross_fs.
                    let t_cross_s = fs_to_s(t_cross_fs);
                    if t_cross_s > analog.time_s() + 5.0e-16 {
                        analog
                            .step_to_exact(t_cross_s)
                            .map_err(|e| AmsError::analog(e.to_string()))?;
                        analog
                            .accept_trial()
                            .map_err(|e| AmsError::analog(e.to_string()))?;
                    }

                    // Fire all triggered A2D & Bidir crossings in deterministic bridge_id order.
                    fire_triggered_crossings(
                        t_cross_fs,
                        &analog,
                        &domains,
                        &mut a2ds,
                        &mut a2d_port_drives,
                        &mut bidirs,
                        &mut digital,
                        &mut bridge_events,
                        &mut stats,
                    )?;

                    reached_fs = t_cross_fs;
                    break;
                }
            }

            master_fs = reached_fs;

            // Merge simultaneous lane updates into one drive, including zero-delay crossings.
            for port in a2d_port_drives.values_mut() {
                while let Some((&(time, lane), &bit)) = port.pending.first_key_value()
                    && time == master_fs
                {
                    port.pending.pop_first();
                    port.set_lane(lane, bit);
                }
                if port.dirty {
                    digital
                        .schedule_drive(master_fs, port.driver, port.to_value())
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    port.dirty = false;
                }
            }

            // Advance periodic clock generators lazily whenever their scheduled edge is reached.
            for clk in &mut clocks {
                if master_fs >= clk.scheduled_until_fs && clk.next_edge_fs <= stop_time_fs {
                    let level = if clk.next_level { Bit::One } else { Bit::Zero };
                    digital
                        .schedule_drive(clk.next_edge_fs, clk.driver, Value::scalar(level))
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    clk.scheduled_until_fs = clk.next_edge_fs;
                    let step = if clk.next_level {
                        clk.high_fs
                    } else {
                        clk.period_fs - clk.high_fs
                    };
                    clk.next_edge_fs = clk.next_edge_fs.saturating_add(step);
                    clk.next_level = !clk.next_level;
                }
            }

            // Advance any active D2A / Bidir ramp corners due at master_fs.
            advance_due_ramps(master_fs, &mut analog, &mut d2as, &mut bidirs)?;

            // Settle digital & reconcile mixed delta cycles at master_fs.
            reconcile_delta_at_tick(
                master_fs,
                config.max_delta_cycles,
                &mut analog,
                &mut digital,
                &domains,
                &mut a2ds,
                &mut a2d_port_drives,
                &mut d2as,
                &mut bidirs,
                &mut diagnostics,
                &mut bridge_events,
                &mut pending_changes,
                &recorded_ports,
                &mut digital_traces,
                &mut stats,
            )?;

            // Check bidirectional electrical contention at settled analog state.
            for bidir in &mut bidirs {
                let dom = &domains[bidir.a2d.domain_idx];
                let dig_val = digital
                    .sample_excluding_driver(bidir.d2a.digital_port, bidir.a2d.digital_driver);
                let dig_drive = extract_bit(&dig_val, bidir.d2a.lane);
                let v_in = analog.sample_accepted(bidir.a2d.analog_node);
                let v_dd = analog.sample_accepted(dom.supply_node);
                let v_ss = analog.sample_accepted(dom.ground_node);
                if bidir.check_contention(
                    master_fs,
                    dig_drive,
                    v_in,
                    v_dd,
                    v_ss,
                    dom,
                    &mut diagnostics,
                ) && bidir.a2d.state != Bit::X
                {
                    let prev = bidir.a2d.state;
                    bidir.a2d.state = Bit::X;
                    let val =
                        single_lane_drive(bidir.a2d.digital_port.width, bidir.a2d.lane, Bit::X);
                    digital
                        .schedule_drive(master_fs, bidir.a2d.digital_driver, val)
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    bridge_events.push(BridgeEvent {
                        time_fs: master_fs,
                        bridge_id: bidir.a2d.bridge_id.clone(),
                        kind: "bidir_contention".to_string(),
                        from: bit_char(prev).to_string(),
                        to: "X".to_string(),
                        analog_v: v_in,
                    });
                    let rep = digital
                        .settle_at(master_fs)
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    stats.digital_events =
                        stats.digital_events.saturating_add(rep.events_processed);
                    digital.drain_changes(&mut pending_changes);
                    record_digital_changes(
                        &mut pending_changes,
                        &recorded_ports,
                        &mut digital_traces,
                    );
                }
            }
        }

        let node_names = analog.node_names().to_vec();
        let vsrc_names = analog.vsrc_names().to_vec();
        let vsrc_branches = analog.vsrc_branch_idx().to_vec();
        let tran_stats = analog
            .finish()
            .map_err(|e| AmsError::analog(e.to_string()))?;
        (node_names, vsrc_names, vsrc_branches, tran_stats)
    };

    let dig_report = digital.finish();
    if let Some(err) = dig_report.error {
        return Err(AmsError::digital(err.to_string()));
    }

    stats.accepted_steps = final_tran_stats.accepted_steps;
    stats.rejected_steps = final_tran_stats.rejected_steps;
    stats.nr_iterations = final_tran_stats.total_nr_iterations;
    stats.lu_factorizations = final_tran_stats.lu_factorizations;
    stats.analog_rows = analog_recorder.len();

    let digest_sha256 = MixedDatasetDoc::compute_digest(
        &analog_recorder.times_s,
        &analog_recorder.flat_values,
        analog_recorder.row_width,
        &digital_traces,
        &bridge_events,
        &diagnostics,
    );

    let analog_raw_rel = if let Some(od) = out_dir
        && overrides.write_raw
    {
        let raw_path = od.join("analog.raw");
        write_binary_raw(
            &raw_path,
            &config.name,
            &analog_node_names,
            &analog_vsrc_names,
            &analog_vsrc_branches,
            &analog_recorder.times_s,
            &analog_recorder.flat_values,
            analog_recorder.row_width,
        )?;
        Some("analog.raw".to_string())
    } else {
        None
    };

    let dataset = MixedDatasetDoc {
        schema: MIXED_DATASET_SCHEMA.to_string(),
        name: config.name.clone(),
        stop_time_fs,
        analog_raw: analog_raw_rel,
        vcd: vcd_rel_and_abs.map(|(rel, _)| rel),
        analog_nodes: analog_node_names.iter().skip(1).cloned().collect(),
        digital_signals: digital_traces,
        bridge_events,
        diagnostics,
        stats,
        digest_sha256,
        wall_ms: overrides
            .measure_wall
            .then(|| t_wall_start.elapsed().as_secs_f64() * 1e3),
    };

    if let Some(od) = out_dir {
        dataset.write_json(&od.join("mixed_dataset.json"))?;
    }

    Ok(AmsRunOutput {
        dataset,
        analog_times_s: analog_recorder.times_s,
        analog_row_width: analog_recorder.row_width,
        analog_flat_values: analog_recorder.flat_values,
        analog_node_names,
    })
}
