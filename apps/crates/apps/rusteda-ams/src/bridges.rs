// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Supply-referenced `A2D`, `D2A`, and `Bidir` Connect Modules with explicit `0/1/X/Z`
//! semantics, directed hysteresis, finite rise/fall ramps, supply-collapse diagnostics, and
//! electrical contention detection.

use rustsim_engine::{DriverHandle, PortHandle};
use rustsim_ir::{Bit, Value};
use rustspice_solver::{NodeHandle, ResistorHandle};
use serde::{Deserialize, Serialize};

use crate::config::{AmsError, UnknownDriveMode};

/// Number of piecewise segments used to shape a finite `tr_fs`/`tf_fs` D2A ramp.
pub const RAMP_SEGMENTS: u64 = 4;

/// Bound supply-rail handles for a single power domain.
#[derive(Clone, Debug)]
pub struct DomainRuntime {
    pub id: String,
    pub supply_node: NodeHandle,
    pub ground_node: NodeHandle,
    pub nominal_v: f64,
    pub collapsed_min_v: f64,
    pub was_collapsed: bool,
}

impl DomainRuntime {
    /// Returns `(v_dd, v_ss, dv, collapsed)`.
    #[inline]
    pub fn rails(&self, v_dd: f64, v_ss: f64) -> (f64, f64, f64, bool) {
        let dv = v_dd - v_ss;
        let collapsed =
            !v_dd.is_finite() || !v_ss.is_finite() || !dv.is_finite() || dv < self.collapsed_min_v;
        (v_dd, v_ss, dv, collapsed)
    }
}

/// Structured bridge diagnostic emitted during co-simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeDiagnostic {
    pub code: String,
    pub time_fs: u64,
    pub bridge_id: String,
    pub message: String,
}

/// Recorded bridge crossing or drive event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeEvent {
    pub time_fs: u64,
    pub bridge_id: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub analog_v: f64,
}

/// Format a 4-state `Bit` canonically (`"0"`, `"1"`, `"X"`, `"Z"`).
pub fn bit_char(bit: Bit) -> &'static str {
    match bit {
        Bit::Zero => "0",
        Bit::One => "1",
        Bit::X => "X",
        Bit::Z => "Z",
    }
}

/// Resolve a declared `bit_index` into `Value`'s 0-based LSB lane offset.
pub fn lane_for_bit_index(
    port: PortHandle,
    bit_index: Option<i64>,
    bridge_id: &str,
) -> Result<usize, AmsError> {
    let Some(idx) = bit_index else {
        if port.width != 1 {
            return Err(AmsError::invalid_input(format!(
                "bridge `{bridge_id}` binds multi-bit port (width {}) without `bit_index`",
                port.width
            )));
        }
        return Ok(0);
    };
    let min_i = port.left.min(port.right);
    let max_i = port.left.max(port.right);
    if idx < min_i || idx > max_i {
        return Err(AmsError::invalid_input(format!(
            "bridge `{bridge_id}` bit_index {idx} outside port range [{}:{}]",
            port.left, port.right
        )));
    }
    let lane = if port.left >= port.right {
        (idx - port.right) as usize
    } else {
        (port.right - idx) as usize
    };
    Ok(lane)
}

/// Extract a single bit lane from a digital `Value`.
#[inline]
pub fn extract_bit(val: &Value, lane: usize) -> Bit {
    val.bit(lane)
}

/// Construct a full-width drive `Value` with `lane` set to `bit` and other lanes `Z`.
pub fn single_lane_drive(width: usize, lane: usize, bit: Bit) -> Value {
    if width == 1 && lane == 0 {
        return Value::scalar(bit);
    }
    let mut val = Value::fill(width, Bit::Z);
    val.set_bit(lane, bit);
    val
}

/// Runtime state of a supply-referenced Analog-to-Digital Connect Module.
#[derive(Clone, Debug)]
pub struct A2dRuntime {
    pub bridge_id: String,
    pub domain_idx: usize,
    pub analog_node: NodeHandle,
    pub digital_port: PortHandle,
    pub digital_driver: DriverHandle,
    pub lane: usize,
    pub v_hi_frac: f64,
    pub v_lo_frac: f64,
    pub t_delay_fs: u64,
    pub state: Bit,
}

impl A2dRuntime {
    /// Evaluate initial DC state at `t = 0`.
    pub fn init_from_dc(&mut self, v_in: f64, v_dd: f64, v_ss: f64, domain: &DomainRuntime) -> Bit {
        let (_, _, dv, collapsed) = domain.rails(v_dd, v_ss);
        if collapsed || !v_in.is_finite() {
            self.state = Bit::X;
            return Bit::X;
        }
        let v_hi = v_ss + self.v_hi_frac * dv;
        let v_lo = v_ss + self.v_lo_frac * dv;
        let v_mid = 0.5 * (v_hi + v_lo);
        self.state = if v_in >= v_hi {
            Bit::One
        } else if v_in <= v_lo {
            Bit::Zero
        } else if v_in >= v_mid {
            Bit::One
        } else {
            Bit::Zero
        };
        self.state
    }

    /// Evaluates the signed crossing residual for the currently armed hysteresis transition.
    ///
    /// A root occurs when `residual` transitions from `< 0.0` at `t_prev` to `>= 0.0` at `t_next`.
    /// Returns `(residual, target_bit)` if the supply is healthy, or `None` if collapsed.
    #[inline]
    pub fn armed_residual(
        &self,
        v_in: f64,
        v_dd: f64,
        v_ss: f64,
        domain: &DomainRuntime,
    ) -> Option<(f64, Bit)> {
        let (_, _, dv, collapsed) = domain.rails(v_dd, v_ss);
        if collapsed || !v_in.is_finite() {
            return None;
        }
        let v_hi = v_ss + self.v_hi_frac * dv;
        let v_lo = v_ss + self.v_lo_frac * dv;
        match self.state {
            Bit::Zero => Some((v_in - v_hi, Bit::One)),
            Bit::One => Some((v_lo - v_in, Bit::Zero)),
            Bit::X | Bit::Z => {
                let r_hi = v_in - v_hi;
                let r_lo = v_lo - v_in;
                if r_hi >= r_lo {
                    Some((r_hi, Bit::One))
                } else {
                    Some((r_lo, Bit::Zero))
                }
            }
        }
    }
}

/// Active piecewise conductance ramp for a D2A or Bidir bridge.
#[derive(Clone, Debug)]
pub struct RampState {
    pub start_fs: u64,
    pub end_fs: u64,
    pub s_start: f64,
    pub s_end: f64,
    pub next_step_idx: u64,
    pub total_steps: u64,
    pub next_corner_fs: u64,
}

/// Runtime state of a supply-referenced Digital-to-Analog Connect Module.
#[derive(Clone, Debug)]
pub struct D2aRuntime {
    pub bridge_id: String,
    pub domain_idx: usize,
    pub digital_port: PortHandle,
    pub lane: usize,
    pub analog_node: NodeHandle,
    pub r_hi: ResistorHandle,
    pub r_lo: ResistorHandle,
    pub g_on: f64,
    pub g_off: f64,
    pub tr_fs: u64,
    pub tf_fs: u64,
    pub x_mode: UnknownDriveMode,
    pub driven_bit: Bit,
    pub current_s: f64,
    pub is_high_z: bool,
    pub drive_changed_fs: u64,
    pub active_ramp: Option<RampState>,
}

impl D2aRuntime {
    /// Compute `(g_hi, g_lo)` for a static 4-state digital value.
    pub fn conductances_for_bit(&self, bit: Bit) -> (f64, f64, f64, bool) {
        match bit {
            Bit::One => (self.g_on, self.g_off, 1.0, false),
            Bit::Zero => (self.g_off, self.g_on, 0.0, false),
            Bit::Z => (self.g_off, self.g_off, 0.5, true),
            Bit::X => match self.x_mode {
                UnknownDriveMode::HighZ => (self.g_off, self.g_off, 0.5, true),
                UnknownDriveMode::MidRail => (0.5 * self.g_on, 0.5 * self.g_on, 0.5, false),
            },
        }
    }

    /// Compute `(g_hi, g_lo)` for normalized drive fraction `s` in `[0.0, 1.0]`.
    #[inline]
    pub fn conductances_for_s(&self, s: f64) -> (f64, f64) {
        let sc = s.clamp(0.0, 1.0);
        let span = self.g_on - self.g_off;
        (self.g_off + sc * span, self.g_off + (1.0 - sc) * span)
    }

    /// Begin a transition to `new_bit` at `now_fs`.
    /// Returns `Some((g_hi, g_lo, is_jump, next_segment_fs))` if conductances must be updated now.
    pub fn start_transition(
        &mut self,
        now_fs: u64,
        new_bit: Bit,
        diagnostics: &mut Vec<BridgeDiagnostic>,
    ) -> Option<(f64, f64, bool, Option<u64>)> {
        if new_bit == self.driven_bit {
            return None;
        }
        let prev_bit = self.driven_bit;
        self.driven_bit = new_bit;
        self.drive_changed_fs = now_fs;
        self.active_ramp = None;

        if new_bit == Bit::X {
            diagnostics.push(BridgeDiagnostic {
                code: "AMS_X_DRIVEN_TO_ANALOG".to_string(),
                time_fs: now_fs,
                bridge_id: self.bridge_id.clone(),
                message: format!(
                    "digital X driven on D2A bridge `{}` (policy: {:?})",
                    self.bridge_id, self.x_mode
                ),
            });
        }

        let ramp_dur = match (prev_bit, new_bit) {
            (_, Bit::One) => self.tr_fs,
            (_, Bit::Zero) => self.tf_fs,
            _ => 0,
        };

        if ramp_dur == 0 || !matches!(new_bit, Bit::Zero | Bit::One) || self.is_high_z {
            let (g_hi, g_lo, s_new, high_z) = self.conductances_for_bit(new_bit);
            self.current_s = s_new;
            self.is_high_z = high_z;
            return Some((g_hi, g_lo, true, None));
        }

        let s_target = if new_bit == Bit::One { 1.0 } else { 0.0 };
        let steps = RAMP_SEGMENTS.min(ramp_dur).max(1);
        let first_dt = (ramp_dur / steps).max(1);
        let first_corner = now_fs.saturating_add(first_dt);
        let first_frac = 1.0 / (steps as f64);
        let s_first = self.current_s + (s_target - self.current_s) * first_frac;
        let (g_hi, g_lo) = self.conductances_for_s(s_first);
        self.is_high_z = false;

        if steps == 1 {
            self.current_s = s_target;
            let (gh, gl) = self.conductances_for_s(s_target);
            return Some((gh, gl, true, None));
        }

        self.active_ramp = Some(RampState {
            start_fs: now_fs,
            end_fs: now_fs.saturating_add(ramp_dur),
            s_start: self.current_s,
            s_end: s_target,
            next_step_idx: 2,
            total_steps: steps,
            next_corner_fs: first_corner,
        });
        self.current_s = s_first;
        Some((g_hi, g_lo, false, Some(first_dt)))
    }

    /// Next scheduled ramp corner timestamp, if a ramp is active.
    #[inline]
    pub fn next_ramp_corner_fs(&self) -> Option<u64> {
        self.active_ramp.as_ref().map(|r| r.next_corner_fs)
    }

    /// Advance active ramp at `now_fs`, returning updated `(g_hi, g_lo, is_final, next_seg_fs)`.
    pub fn advance_ramp(&mut self, now_fs: u64) -> Option<(f64, f64, bool, Option<u64>)> {
        let mut ramp = self.active_ramp.take()?;
        if now_fs < ramp.next_corner_fs {
            self.active_ramp = Some(ramp);
            return None;
        }
        let step_idx = ramp.next_step_idx;
        let total = ramp.total_steps;
        let frac = (step_idx as f64 / total as f64).min(1.0);
        let s_next = ramp.s_start + (ramp.s_end - ramp.s_start) * frac;
        if step_idx >= total || now_fs >= ramp.end_fs {
            self.current_s = ramp.s_end;
            let (gh, gl) = self.conductances_for_s(self.current_s);
            return Some((gh, gl, true, None));
        }
        self.current_s = s_next;
        let (g_hi, g_lo) = self.conductances_for_s(s_next);
        let next_idx = step_idx + 1;
        let dur = ramp.end_fs.saturating_sub(ramp.start_fs);
        let next_corner = if next_idx >= total {
            ramp.end_fs
        } else {
            ramp.start_fs
                .saturating_add(dur.saturating_mul(next_idx) / total)
        };
        let next_seg = next_corner.saturating_sub(now_fs).max(1);
        ramp.next_step_idx = next_idx;
        ramp.next_corner_fs = next_corner;
        self.active_ramp = Some(ramp);
        Some((g_hi, g_lo, false, Some(next_seg)))
    }
}

/// Runtime state of a Bidirectional Connect Module (decoupled D2A actuator + A2D sensor).
#[derive(Clone, Debug)]
pub struct BidirRuntime {
    pub d2a: D2aRuntime,
    pub a2d: A2dRuntime,
    pub last_contention_fs: Option<u64>,
}

impl BidirRuntime {
    /// Detect electrical contention when digital actively drives `0`/`1` while the settled
    /// analog node voltage stays on the opposite side of the hysteresis threshold.
    pub fn check_contention(
        &mut self,
        now_fs: u64,
        digital_drive: Bit,
        v_analog: f64,
        v_dd: f64,
        v_ss: f64,
        domain: &DomainRuntime,
        diagnostics: &mut Vec<BridgeDiagnostic>,
    ) -> bool {
        if self.d2a.active_ramp.is_some() {
            return false;
        }
        // Allow finite RC settling past a drive transition before diagnosing steady-state contention.
        let grace_fs = self.d2a.tr_fs.max(self.d2a.tf_fs).max(1_000_000);
        if now_fs < self.d2a.drive_changed_fs.saturating_add(grace_fs) {
            return false;
        }
        let (_, _, dv, collapsed) = domain.rails(v_dd, v_ss);
        if collapsed || !v_analog.is_finite() {
            return false;
        }
        let v_hi = v_ss + self.a2d.v_hi_frac * dv;
        let v_lo = v_ss + self.a2d.v_lo_frac * dv;
        let contended = match digital_drive {
            Bit::One => v_analog <= v_lo,
            Bit::Zero => v_analog >= v_hi,
            Bit::X | Bit::Z => false,
        };
        if contended && self.last_contention_fs != Some(now_fs) {
            self.last_contention_fs = Some(now_fs);
            diagnostics.push(BridgeDiagnostic {
                code: "AMS_BIDIR_CONTENTION".to_string(),
                time_fs: now_fs,
                bridge_id: self.a2d.bridge_id.clone(),
                message: format!(
                    "bidirectional contention on `{}`: digital drives {} while analog node is {:.4} V (rails [{:.3}, {:.3}] V)",
                    self.a2d.bridge_id,
                    bit_char(digital_drive),
                    v_analog,
                    v_ss,
                    v_dd
                ),
            });
        }
        contended
    }
}
