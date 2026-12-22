// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Crossing localization, supply collapse monitoring, ramp stepping, and delta-cycle
//! reconciliation for `rusteda-ams`.

use std::collections::{BTreeMap, HashSet};

use rustsim_engine::{DigitalChange, DigitalSession, PortHandle};
use rustsim_ir::Bit;
use rustspice_solver::TransientSession;

use crate::bridges::{
    A2dRuntime, BidirRuntime, BridgeDiagnostic, BridgeEvent, D2aRuntime, DomainRuntime, bit_char,
    extract_bit, single_lane_drive,
};
use crate::config::AmsError;
use crate::dataset::{CoSimStats, DigitalTraceDoc};
use crate::scheduler::{A2dPortDrive, fs_to_s, s_to_fs_ceil};

pub(crate) fn earliest_ramp_corner(d2as: &[D2aRuntime], bidirs: &[BidirRuntime]) -> Option<u64> {
    d2as.iter()
        .filter_map(D2aRuntime::next_ramp_corner_fs)
        .chain(bidirs.iter().filter_map(|b| b.d2a.next_ramp_corner_fs()))
        .min()
}

pub(crate) fn advance_due_ramps(
    now_fs: u64,
    analog: &mut TransientSession<'_>,
    d2as: &mut [D2aRuntime],
    bidirs: &mut [BidirRuntime],
) -> Result<(), AmsError> {
    let mut any_changed = false;
    let mut min_next_seg_fs: Option<u64> = None;
    for d2a in d2as.iter_mut().chain(bidirs.iter_mut().map(|b| &mut b.d2a)) {
        if let Some((g_hi, g_lo, _is_final, next_seg)) = d2a.advance_ramp(now_fs) {
            analog
                .set_bridge_conductance(d2a.r_hi, g_hi)
                .map_err(|e| AmsError::analog(e.to_string()))?;
            analog
                .set_bridge_conductance(d2a.r_lo, g_lo)
                .map_err(|e| AmsError::analog(e.to_string()))?;
            any_changed = true;
            if let Some(seg) = next_seg {
                min_next_seg_fs = Some(min_next_seg_fs.map_or(seg, |m| m.min(seg)));
            }
        }
    }
    if any_changed {
        analog
            .notify_external_breakpoint(false, min_next_seg_fs.map(fs_to_s))
            .map_err(|e| AmsError::analog(e.to_string()))?;
    }
    Ok(())
}

pub(crate) fn detect_any_crossing(
    analog: &TransientSession<'_>,
    domains: &[DomainRuntime],
    a2ds: &[A2dRuntime],
    bidirs: &[BidirRuntime],
) -> bool {
    for a2d in a2ds.iter().chain(bidirs.iter().map(|b| &b.a2d)) {
        let dom = &domains[a2d.domain_idx];
        let v_prev = analog.sample_accepted(a2d.analog_node);
        let vdd_prev = analog.sample_accepted(dom.supply_node);
        let vss_prev = analog.sample_accepted(dom.ground_node);
        let Some(v_next) = analog.sample_trial(a2d.analog_node) else {
            continue;
        };
        let vdd_next = analog.sample_trial(dom.supply_node).unwrap_or(vdd_prev);
        let vss_next = analog.sample_trial(dom.ground_node).unwrap_or(vss_prev);

        let r_prev = a2d.armed_residual(v_prev, vdd_prev, vss_prev, dom);
        let r_next = a2d.armed_residual(v_next, vdd_next, vss_next, dom);
        if let (Some((rp, _)), Some((rn, _))) = (r_prev, r_next)
            && rp < 0.0
            && rn >= 0.0
        {
            return true;
        }
    }
    false
}

pub(crate) fn max_armed_residual_accepted(
    analog: &TransientSession<'_>,
    domains: &[DomainRuntime],
    a2ds: &[A2dRuntime],
    bidirs: &[BidirRuntime],
) -> f64 {
    let mut best = f64::NEG_INFINITY;
    for a2d in a2ds.iter().chain(bidirs.iter().map(|b| &b.a2d)) {
        let dom = &domains[a2d.domain_idx];
        let v = analog.sample_accepted(a2d.analog_node);
        let vdd = analog.sample_accepted(dom.supply_node);
        let vss = analog.sample_accepted(dom.ground_node);
        if let Some((r, _)) = a2d.armed_residual(v, vdd, vss, dom)
            && r > best
        {
            best = r;
        }
    }
    best
}

pub(crate) fn max_armed_residual_trial(
    analog: &TransientSession<'_>,
    domains: &[DomainRuntime],
    a2ds: &[A2dRuntime],
    bidirs: &[BidirRuntime],
) -> f64 {
    let mut best = f64::NEG_INFINITY;
    for a2d in a2ds.iter().chain(bidirs.iter().map(|b| &b.a2d)) {
        let dom = &domains[a2d.domain_idx];
        let v = analog.sample_trial(a2d.analog_node).unwrap_or(f64::NAN);
        let vdd = analog.sample_trial(dom.supply_node).unwrap_or(f64::NAN);
        let vss = analog.sample_trial(dom.ground_node).unwrap_or(f64::NAN);
        if let Some((r, _)) = a2d.armed_residual(v, vdd, vss, dom)
            && r > best
        {
            best = r;
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn localize_earliest_crossing(
    analog: &mut TransientSession<'_>,
    domains: &[DomainRuntime],
    a2ds: &[A2dRuntime],
    bidirs: &[BidirRuntime],
    t_prev: f64,
    t_next: f64,
    f_lo_init: f64,
    f_hi_init: f64,
    tol_s: f64,
    master_fs: u64,
    barrier_fs: u64,
    stats: &mut CoSimStats,
) -> Result<u64, AmsError> {
    let mut t_lo = t_prev;
    let mut t_hi = t_next;
    let mut f_lo = f_lo_init;
    let mut f_hi = f_hi_init;
    let mut side: i8 = 0; // Illinois damping tracker

    let stop_width = (0.25 * tol_s).max(5.0e-16);
    for iter in 0..64u32 {
        if (t_hi - t_lo) <= stop_width || s_to_fs_ceil(t_hi) <= s_to_fs_ceil(t_lo).saturating_add(1)
        {
            break;
        }
        // Safeguarded Illinois (Regula-Falsi) with periodic bisection fallback.
        let use_bisect =
            iter % 4 == 3 || !f_lo.is_finite() || !f_hi.is_finite() || (f_hi - f_lo).abs() <= 1e-18;
        let t_mid = if use_bisect {
            0.5 * (t_lo + t_hi)
        } else {
            let sec = t_lo - f_lo * (t_hi - t_lo) / (f_hi - f_lo);
            let margin = 0.08 * (t_hi - t_lo);
            sec.clamp(t_lo + margin, t_hi - margin)
        };

        analog
            .step_to_exact(t_mid)
            .map_err(|e| AmsError::analog(e.to_string()))?;
        stats.crossing_refinements += 1;
        let f_mid = max_armed_residual_trial(analog, domains, a2ds, bidirs);
        analog.reject_trial();

        if f_mid >= 0.0 {
            t_hi = t_mid;
            f_hi = f_mid;
            if side == 1 {
                f_lo *= 0.5;
            }
            side = 1;
        } else {
            t_lo = t_mid;
            f_lo = f_mid;
            if side == -1 {
                f_hi *= 0.5;
            }
            side = -1;
        }
    }

    // Causal upward rounding to integer master fs tick.
    let raw_fs = s_to_fs_ceil(t_hi);
    let min_fs = master_fs.saturating_add(1).min(barrier_fs);
    Ok(raw_fs.clamp(min_fs, barrier_fs))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_supply_collapse(
    now_fs: u64,
    analog: &TransientSession<'_>,
    domains: &mut [DomainRuntime],
    a2ds: &mut [A2dRuntime],
    a2d_port_drives: &mut BTreeMap<usize, A2dPortDrive>,
    bidirs: &mut [BidirRuntime],
    digital: &mut DigitalSession<'_, '_>,
    diagnostics: &mut Vec<BridgeDiagnostic>,
    bridge_events: &mut Vec<BridgeEvent>,
    stats: &mut CoSimStats,
) -> Result<(), AmsError> {
    for (dom_idx, dom) in domains.iter_mut().enumerate() {
        let v_dd = analog.sample_accepted(dom.supply_node);
        let v_ss = analog.sample_accepted(dom.ground_node);
        let (_, _, dv, collapsed) = dom.rails(v_dd, v_ss);
        if collapsed && !dom.was_collapsed {
            dom.was_collapsed = true;
            diagnostics.push(BridgeDiagnostic {
                code: "AMS_SUPPLY_COLLAPSED".to_string(),
                time_fs: now_fs,
                bridge_id: dom.id.clone(),
                message: format!(
                    "power domain `{}` rail delta {:.4} V fell below collapse floor {:.4} V",
                    dom.id, dv, dom.collapsed_min_v
                ),
            });
            for a2d in a2ds.iter_mut() {
                if a2d.domain_idx == dom_idx && a2d.state != Bit::X {
                    let prev = a2d.state;
                    a2d.state = Bit::X;
                    let v_in = analog.sample_accepted(a2d.analog_node);
                    if let Some(pd) = a2d_port_drives.get_mut(&a2d.digital_port.signal_id) {
                        pd.pending.retain(|&(_, lane), _| lane != a2d.lane);
                        pd.set_lane(a2d.lane, Bit::X);
                    }
                    bridge_events.push(BridgeEvent {
                        time_fs: now_fs,
                        bridge_id: a2d.bridge_id.clone(),
                        kind: "a2d_supply_collapse".to_string(),
                        from: bit_char(prev).to_string(),
                        to: "X".to_string(),
                        analog_v: v_in,
                    });
                    stats.bridge_transitions += 1;
                }
            }
            for pd in a2d_port_drives.values_mut() {
                if pd.dirty {
                    digital
                        .schedule_drive(now_fs, pd.driver, pd.to_value())
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    pd.dirty = false;
                }
            }
            for bidir in bidirs.iter_mut() {
                if bidir.a2d.domain_idx == dom_idx && bidir.a2d.state != Bit::X {
                    let prev = bidir.a2d.state;
                    bidir.a2d.state = Bit::X;
                    let v_in = analog.sample_accepted(bidir.a2d.analog_node);
                    let val =
                        single_lane_drive(bidir.a2d.digital_port.width, bidir.a2d.lane, Bit::X);
                    digital
                        .schedule_drive(now_fs, bidir.a2d.digital_driver, val)
                        .map_err(|e| AmsError::digital(e.to_string()))?;
                    bridge_events.push(BridgeEvent {
                        time_fs: now_fs,
                        bridge_id: bidir.a2d.bridge_id.clone(),
                        kind: "bidir_supply_collapse".to_string(),
                        from: bit_char(prev).to_string(),
                        to: "X".to_string(),
                        analog_v: v_in,
                    });
                    stats.bridge_transitions += 1;
                }
            }
        } else if !collapsed {
            dom.was_collapsed = false;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fire_triggered_crossings(
    t_cross_fs: u64,
    analog: &TransientSession<'_>,
    domains: &[DomainRuntime],
    a2ds: &mut [A2dRuntime],
    a2d_port_drives: &mut BTreeMap<usize, A2dPortDrive>,
    bidirs: &mut [BidirRuntime],
    digital: &mut DigitalSession<'_, '_>,
    bridge_events: &mut Vec<BridgeEvent>,
    stats: &mut CoSimStats,
) -> Result<(), AmsError> {
    for a2d in a2ds.iter_mut() {
        let dom = &domains[a2d.domain_idx];
        let v_in = analog.sample_accepted(a2d.analog_node);
        let v_dd = analog.sample_accepted(dom.supply_node);
        let v_ss = analog.sample_accepted(dom.ground_node);
        if let Some((res, target_bit)) = a2d.armed_residual(v_in, v_dd, v_ss, dom)
            && res >= -1e-9
            && target_bit != a2d.state
        {
            let prev = a2d.state;
            a2d.state = target_bit;
            let deliver_fs = t_cross_fs.saturating_add(a2d.t_delay_fs);
            let pd = a2d_port_drives
                .get_mut(&a2d.digital_port.signal_id)
                .ok_or_else(|| {
                    AmsError::digital(format!("missing A2D driver for {}", a2d.bridge_id))
                })?;
            pd.pending.insert((deliver_fs, a2d.lane), target_bit);
            bridge_events.push(BridgeEvent {
                time_fs: t_cross_fs,
                bridge_id: a2d.bridge_id.clone(),
                kind: "a2d_crossing".to_string(),
                from: bit_char(prev).to_string(),
                to: bit_char(target_bit).to_string(),
                analog_v: v_in,
            });
            stats.crossing_count += 1;
            stats.bridge_transitions += 1;
        }
    }
    for bidir in bidirs.iter_mut() {
        let dom = &domains[bidir.a2d.domain_idx];
        let v_in = analog.sample_accepted(bidir.a2d.analog_node);
        let v_dd = analog.sample_accepted(dom.supply_node);
        let v_ss = analog.sample_accepted(dom.ground_node);
        if let Some((res, target_bit)) = bidir.a2d.armed_residual(v_in, v_dd, v_ss, dom)
            && res >= -1e-9
            && target_bit != bidir.a2d.state
        {
            let prev = bidir.a2d.state;
            bidir.a2d.state = target_bit;
            let deliver_fs = t_cross_fs.saturating_add(bidir.a2d.t_delay_fs);
            let dig_val =
                digital.sample_excluding_driver(bidir.d2a.digital_port, bidir.a2d.digital_driver);
            let dig_drive = extract_bit(&dig_val, bidir.d2a.lane);
            let sense_bit = if matches!(dig_drive, Bit::Zero | Bit::One) {
                Bit::Z
            } else {
                target_bit
            };
            let val = single_lane_drive(bidir.a2d.digital_port.width, bidir.a2d.lane, sense_bit);
            digital
                .schedule_drive(deliver_fs, bidir.a2d.digital_driver, val)
                .map_err(|e| AmsError::digital(e.to_string()))?;
            bridge_events.push(BridgeEvent {
                time_fs: t_cross_fs,
                bridge_id: bidir.a2d.bridge_id.clone(),
                kind: "bidir_sense_crossing".to_string(),
                from: bit_char(prev).to_string(),
                to: bit_char(target_bit).to_string(),
                analog_v: v_in,
            });
            stats.crossing_count += 1;
            stats.bridge_transitions += 1;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn reconcile_delta_at_tick(
    now_fs: u64,
    max_delta_cycles: u32,
    analog: &mut TransientSession<'_>,
    digital: &mut DigitalSession<'_, '_>,
    domains: &[DomainRuntime],
    a2ds: &mut [A2dRuntime],
    a2d_port_drives: &mut BTreeMap<usize, A2dPortDrive>,
    d2as: &mut [D2aRuntime],
    bidirs: &mut [BidirRuntime],
    diagnostics: &mut Vec<BridgeDiagnostic>,
    bridge_events: &mut Vec<BridgeEvent>,
    pending_changes: &mut Vec<DigitalChange>,
    recorded_ports: &BTreeMap<usize, (String, PortHandle)>,
    digital_traces: &mut BTreeMap<String, DigitalTraceDoc>,
    stats: &mut CoSimStats,
) -> Result<(), AmsError> {
    let mut seen_signatures: HashSet<Vec<u8>> = HashSet::new();
    let mut oscillating_ids: Vec<String> = Vec::new();

    for iter in 0..=max_delta_cycles {
        let rep = digital
            .settle_at(now_fs)
            .map_err(|e| AmsError::digital(e.to_string()))?;
        stats.digital_events = stats.digital_events.saturating_add(rep.events_processed);
        digital.drain_changes(pending_changes);
        record_digital_changes(pending_changes, recorded_ports, digital_traces);

        let mut any_d2a_changed = false;
        let mut any_instant_jump = false;
        let mut min_next_seg_fs: Option<u64> = None;

        for d2a in d2as.iter_mut() {
            let new_bit = extract_bit(digital.sample(d2a.digital_port), d2a.lane);
            let old_bit = d2a.driven_bit;
            if let Some((g_hi, g_lo, is_jump, next_seg)) =
                d2a.start_transition(now_fs, new_bit, diagnostics)
            {
                analog
                    .set_bridge_conductance(d2a.r_hi, g_hi)
                    .map_err(|e| AmsError::analog(e.to_string()))?;
                analog
                    .set_bridge_conductance(d2a.r_lo, g_lo)
                    .map_err(|e| AmsError::analog(e.to_string()))?;
                let v_node = analog.sample_accepted(d2a.analog_node);
                bridge_events.push(BridgeEvent {
                    time_fs: now_fs,
                    bridge_id: d2a.bridge_id.clone(),
                    kind: "d2a_drive".to_string(),
                    from: bit_char(old_bit).to_string(),
                    to: bit_char(new_bit).to_string(),
                    analog_v: v_node,
                });
                stats.bridge_transitions += 1;
                oscillating_ids.push(d2a.bridge_id.clone());
                any_d2a_changed = true;
                any_instant_jump |= is_jump;
                if let Some(seg) = next_seg {
                    min_next_seg_fs = Some(min_next_seg_fs.map_or(seg, |m| m.min(seg)));
                }
            }
        }

        for bidir in bidirs.iter_mut() {
            let dig_val =
                digital.sample_excluding_driver(bidir.d2a.digital_port, bidir.a2d.digital_driver);
            let new_bit = extract_bit(&dig_val, bidir.d2a.lane);
            let old_bit = bidir.d2a.driven_bit;
            if let Some((g_hi, g_lo, is_jump, next_seg)) =
                bidir.d2a.start_transition(now_fs, new_bit, diagnostics)
            {
                let sense_out = if matches!(new_bit, Bit::Zero | Bit::One) {
                    Bit::Z
                } else {
                    bidir.a2d.state
                };
                let val =
                    single_lane_drive(bidir.a2d.digital_port.width, bidir.a2d.lane, sense_out);
                digital
                    .schedule_drive(now_fs, bidir.a2d.digital_driver, val)
                    .map_err(|e| AmsError::digital(e.to_string()))?;
                let settle_bidir = digital
                    .settle_at(now_fs)
                    .map_err(|e| AmsError::digital(e.to_string()))?;
                stats.digital_events = stats
                    .digital_events
                    .saturating_add(settle_bidir.events_processed);
                digital.drain_changes(pending_changes);
                record_digital_changes(pending_changes, recorded_ports, digital_traces);
                analog
                    .set_bridge_conductance(bidir.d2a.r_hi, g_hi)
                    .map_err(|e| AmsError::analog(e.to_string()))?;
                analog
                    .set_bridge_conductance(bidir.d2a.r_lo, g_lo)
                    .map_err(|e| AmsError::analog(e.to_string()))?;
                let v_node = analog.sample_accepted(bidir.d2a.analog_node);
                bridge_events.push(BridgeEvent {
                    time_fs: now_fs,
                    bridge_id: bidir.d2a.bridge_id.clone(),
                    kind: "bidir_drive".to_string(),
                    from: bit_char(old_bit).to_string(),
                    to: bit_char(new_bit).to_string(),
                    analog_v: v_node,
                });
                stats.bridge_transitions += 1;
                oscillating_ids.push(bidir.d2a.bridge_id.clone());
                any_d2a_changed = true;
                any_instant_jump |= is_jump;
                if let Some(seg) = next_seg {
                    min_next_seg_fs = Some(min_next_seg_fs.map_or(seg, |m| m.min(seg)));
                }
            }
        }

        if !any_d2a_changed {
            stats.delta_cycles_max = stats.delta_cycles_max.max(iter);
            return Ok(());
        }

        analog
            .notify_external_breakpoint(any_instant_jump, min_next_seg_fs.map(fs_to_s))
            .map_err(|e| AmsError::analog(e.to_string()))?;

        // Zero-delay algebraic feedthrough check when a jump occurred at `now_fs`:
        // probe a minimal 1e-16 s tentative step (rolled back immediately!) to detect purely
        // resistive combinational loops (A2D -> ~ -> D2A on same node with zero capacitance).
        if any_instant_jump && now_fs < u64::MAX - 1 {
            let probe_t = (analog.time_s() + 1e-16).min(analog.tstop_s());
            if probe_t > analog.time_s() + 1e-19 && analog.step_to_exact(probe_t).is_ok() {
                let mut immediate_a2d = false;
                for a2d in a2ds.iter_mut() {
                    let dom = &domains[a2d.domain_idx];
                    if let (Some(v_in), Some(v_dd), Some(v_ss)) = (
                        analog.sample_trial(a2d.analog_node),
                        analog.sample_trial(dom.supply_node),
                        analog.sample_trial(dom.ground_node),
                    ) && let Some((res, target)) = a2d.armed_residual(v_in, v_dd, v_ss, dom)
                        && res >= 0.0
                        && target != a2d.state
                        && a2d.t_delay_fs == 0
                    {
                        a2d.state = target;
                        if let Some(pd) = a2d_port_drives.get_mut(&a2d.digital_port.signal_id) {
                            pd.set_lane(a2d.lane, target);
                        }
                        oscillating_ids.push(a2d.bridge_id.clone());
                        immediate_a2d = true;
                    }
                }
                analog.reject_trial();
                if immediate_a2d {
                    for pd in a2d_port_drives.values_mut() {
                        if pd.dirty {
                            digital
                                .schedule_drive(now_fs, pd.driver, pd.to_value())
                                .map_err(|e| AmsError::digital(e.to_string()))?;
                            pd.dirty = false;
                        }
                    }
                    let sig = boundary_signature(a2ds, d2as, bidirs);
                    if !seen_signatures.insert(sig) || iter >= max_delta_cycles {
                        oscillating_ids.sort();
                        oscillating_ids.dedup();
                        return Err(AmsError::deadlock(format!(
                            "mixed-signal zero-delay delta-cycle deadlock at {now_fs} fs after {} iterations across bridges [{}]",
                            iter + 1,
                            oscillating_ids.join(", ")
                        )));
                    }
                    continue;
                }
            }
        }

        let sig = boundary_signature(a2ds, d2as, bidirs);
        if !seen_signatures.insert(sig) || iter >= max_delta_cycles {
            oscillating_ids.sort();
            oscillating_ids.dedup();
            return Err(AmsError::deadlock(format!(
                "mixed-signal delta-cycle limit ({max_delta_cycles}) or repeated state at {now_fs} fs across bridges [{}]",
                oscillating_ids.join(", ")
            )));
        }

        // If no immediate A2D feedback occurred, digital is already settled at `now_fs`.
        if digital.next_event_fs() != Some(now_fs) {
            stats.delta_cycles_max = stats.delta_cycles_max.max(iter + 1);
            return Ok(());
        }
    }

    oscillating_ids.sort();
    oscillating_ids.dedup();
    Err(AmsError::deadlock(format!(
        "mixed-signal delta-cycle cap ({max_delta_cycles}) exceeded at {now_fs} fs across bridges [{}]",
        oscillating_ids.join(", ")
    )))
}

pub(crate) fn boundary_signature(
    a2ds: &[A2dRuntime],
    d2as: &[D2aRuntime],
    bidirs: &[BidirRuntime],
) -> Vec<u8> {
    let mut sig = Vec::with_capacity(a2ds.len() + d2as.len() + bidirs.len() * 2);
    for a in a2ds {
        sig.push(bit_tag(a.state));
    }
    for d in d2as {
        sig.push(bit_tag(d.driven_bit));
    }
    for b in bidirs {
        sig.push(bit_tag(b.a2d.state));
        sig.push(bit_tag(b.d2a.driven_bit));
    }
    sig
}

#[inline]
pub(crate) fn bit_tag(bit: Bit) -> u8 {
    match bit {
        Bit::Zero => 0,
        Bit::One => 1,
        Bit::X => 2,
        Bit::Z => 3,
    }
}

pub(crate) fn record_digital_changes(
    changes: &mut Vec<DigitalChange>,
    recorded_ports: &BTreeMap<usize, (String, PortHandle)>,
    traces: &mut BTreeMap<String, DigitalTraceDoc>,
) {
    for ch in changes.drain(..) {
        if let Some((name, _)) = recorded_ports.get(&ch.port.signal_id)
            && let Some(tr) = traces.get_mut(name)
        {
            let digits = ch.value.binary_digits();
            match tr.transitions.last_mut() {
                Some((last_t, last_v)) if *last_t == ch.time_fs => {
                    *last_v = digits;
                    let len = tr.transitions.len();
                    if len >= 2 && tr.transitions[len - 2].1 == tr.transitions[len - 1].1 {
                        tr.transitions.pop();
                    }
                }
                Some((_, last_v)) if *last_v == digits => {}
                _ => tr.transitions.push((ch.time_fs, digits)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{AMS_RUN_SCHEMA, AmsRunConfig, RunOverrides, run_cosim};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn unequal_a2d_delays_merge_lanes_at_delivery() {
        let dir = tempdir().unwrap();
        let path = dir.path();
        fs::write(
            path.join("bus.sv"),
            "module bus_test(input wire [1:0] data, output wire [1:0] y);\n\
             assign y = data; endmodule\n",
        )
        .unwrap();
        fs::write(
            path.join("bus.sp"),
            "* simultaneous rising edges\nVDD vdd 0 1.2\nVSS vss 0 0\n\
             VIN vin 0 PWL(0 0 1n 0 2n 1.2)\nR1 vin 0 1k\n.end\n",
        )
        .unwrap();
        let cfg: AmsRunConfig = serde_json::from_value(serde_json::json!({
            "schema": AMS_RUN_SCHEMA, "name":"bus_test", "stop_time_fs":3_000_000,
            "tstep_s":1e-11, "tmax_s":2e-11, "crossing_tol_fs":10, "max_delta_cycles":64,
            "analog":{"netlist":"bus.sp"}, "digital":{"top":"bus_test","sources":["bus.sv"]},
            "power_domains":{"core":{"supply_net":"vdd","ground_net":"vss","nominal_v":1.2}},
            "bridges":[
                {"bridge_id":"a_slow","kind":"a2d","domain_id":"core","analog_net":"vin",
                 "digital_port":"data","bit_index":0,"t_delay_fs":100_000},
                {"bridge_id":"b_fast","kind":"a2d","domain_id":"core","analog_net":"vin",
                 "digital_port":"data","bit_index":1,"t_delay_fs":0}
            ]
        }))
        .unwrap();
        let result = run_cosim(&cfg, path, None, &RunOverrides::default()).unwrap();
        let transitions = &result.dataset.digital_signals["data"].transitions;
        let (early, late) = (
            &transitions[transitions.len() - 2],
            transitions.last().unwrap(),
        );
        assert_eq!(early.1, "10");
        assert_eq!(late.1, "11");
        assert_eq!(late.0 - early.0, 100_000);
    }
}
