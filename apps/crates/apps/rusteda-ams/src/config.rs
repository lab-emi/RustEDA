// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Configuration schemas (`rusteda.ams-run.v1`) and path/override resolution for `rusteda-ams`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

pub const AMS_RUN_SCHEMA: &str = "rusteda.ams-run.v1";

fn check_schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = String::deserialize(de)?;
    if value != AMS_RUN_SCHEMA {
        return Err(serde::de::Error::custom(format!(
            "expected schema `{AMS_RUN_SCHEMA}`, got `{value}`"
        )));
    }
    Ok(value)
}

fn default_crossing_tol_fs() -> u64 {
    1_000
}

fn default_max_delta_cycles() -> u32 {
    64
}

fn default_v_hi_frac() -> f64 {
    0.7
}

fn default_v_lo_frac() -> f64 {
    0.3
}

fn default_r_on_ohm() -> f64 {
    50.0
}

fn default_r_off_ohm() -> f64 {
    1.0e9
}

fn default_collapsed_min_frac() -> f64 {
    0.25
}

/// Top-level co-simulation run manifest (`rusteda.ams-run.v1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsRunConfig {
    #[serde(deserialize_with = "check_schema")]
    pub schema: String,
    pub name: String,
    pub stop_time_fs: u64,
    pub tstep_s: f64,
    #[serde(default)]
    pub tmax_s: Option<f64>,
    #[serde(default = "default_crossing_tol_fs")]
    pub crossing_tol_fs: u64,
    #[serde(default = "default_max_delta_cycles")]
    pub max_delta_cycles: u32,
    #[serde(default)]
    pub threads: Option<usize>,
    pub analog: AnalogConfig,
    pub digital: DigitalConfig,
    pub power_domains: BTreeMap<String, PowerDomainConfig>,
    pub bridges: Vec<BridgeSpec>,
    #[serde(default)]
    pub record_signals: Vec<String>,
}

impl AmsRunConfig {
    /// Load and validate a JSON manifest from `path`.
    pub fn load(path: &Path) -> Result<Self, AmsError> {
        let raw = fs::read_to_string(path).map_err(|e| {
            AmsError::io(format!("cannot read AMS config `{}`: {e}", path.display()))
        })?;
        let cfg: Self = serde_json::from_str(&raw).map_err(|e| {
            AmsError::invalid_input(format!("invalid AMS config `{}`: {e}", path.display()))
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validate numerical invariants before allocating solver sessions.
    pub fn validate(&self) -> Result<(), AmsError> {
        if self.stop_time_fs == 0 {
            return Err(AmsError::invalid_input("stop_time_fs must be positive"));
        }
        if !self.tstep_s.is_finite() || self.tstep_s <= 0.0 {
            return Err(AmsError::invalid_input(
                "tstep_s must be finite and positive",
            ));
        }
        if let Some(tmax) = self.tmax_s
            && (!tmax.is_finite() || tmax <= 0.0)
        {
            return Err(AmsError::invalid_input(
                "tmax_s must be finite and positive",
            ));
        }
        if self.crossing_tol_fs == 0 {
            return Err(AmsError::invalid_input("crossing_tol_fs must be >= 1"));
        }
        if self.max_delta_cycles == 0 {
            return Err(AmsError::invalid_input("max_delta_cycles must be >= 1"));
        }
        if self.digital.top.trim().is_empty() {
            return Err(AmsError::invalid_input("digital.top must be non-empty"));
        }
        if self.digital.sources.is_empty() {
            return Err(AmsError::invalid_input(
                "digital.sources must list at least one Verilog/SystemVerilog source",
            ));
        }
        for (id, dom) in &self.power_domains {
            if !dom.nominal_v.is_finite() || dom.nominal_v <= 0.0 {
                return Err(AmsError::invalid_input(format!(
                    "power domain `{id}` nominal_v must be positive"
                )));
            }
        }
        for bridge in &self.bridges {
            if !self.power_domains.contains_key(&bridge.domain_id) {
                return Err(AmsError::invalid_input(format!(
                    "bridge `{}` references unknown power domain `{}`",
                    bridge.bridge_id, bridge.domain_id
                )));
            }
            if matches!(bridge.kind, BridgeKindSpec::A2d | BridgeKindSpec::Bidir)
                && (!(0.0..1.0).contains(&bridge.v_lo_frac)
                    || !(0.0..1.0).contains(&bridge.v_hi_frac)
                    || bridge.v_lo_frac > bridge.v_hi_frac)
            {
                return Err(AmsError::invalid_input(format!(
                    "bridge `{}` requires 0 < v_lo_frac <= v_hi_frac < 1",
                    bridge.bridge_id
                )));
            }
            if matches!(bridge.kind, BridgeKindSpec::D2a | BridgeKindSpec::Bidir) {
                if !bridge.r_on_ohm.is_finite()
                    || bridge.r_on_ohm <= 0.0
                    || !bridge.r_off_ohm.is_finite()
                    || bridge.r_off_ohm <= bridge.r_on_ohm
                {
                    return Err(AmsError::invalid_input(format!(
                        "bridge `{}` requires 0 < r_on_ohm < r_off_ohm",
                        bridge.bridge_id
                    )));
                }
                if bridge.r_hi_resistor.is_none() || bridge.r_lo_resistor.is_none() {
                    return Err(AmsError::invalid_input(format!(
                        "bridge `{}` requires r_hi_resistor and r_lo_resistor",
                        bridge.bridge_id
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Analog partition settings (`RustSpice`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalogConfig {
    pub netlist: PathBuf,
    #[serde(default)]
    pub pdk: Option<String>,
    #[serde(default)]
    pub corner: Option<String>,
    #[serde(default)]
    pub extracted_view: bool,
    #[serde(default)]
    pub includes: Vec<PathBuf>,
    #[serde(default)]
    pub osdi: Vec<PathBuf>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub uic: bool,
    #[serde(default)]
    pub reltol: Option<f64>,
    #[serde(default)]
    pub vntol: Option<f64>,
    #[serde(default)]
    pub trtol: Option<f64>,
    #[serde(default)]
    pub method: Option<String>,
}

/// Digital partition settings (`RustSim`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigitalConfig {
    pub top: String,
    pub sources: Vec<PathBuf>,
    #[serde(default)]
    pub libs: Vec<PathBuf>,
    #[serde(default)]
    pub includes: Vec<PathBuf>,
    #[serde(default)]
    pub defines: BTreeMap<String, String>,
    #[serde(default)]
    pub sdf: Option<PathBuf>,
    #[serde(default)]
    pub sdf_scope: Option<String>,
    #[serde(default)]
    pub sdf_corner: Option<String>,
    #[serde(default)]
    pub clock: Option<ClockSpec>,
    #[serde(default)]
    pub clocks: Vec<ClockSpec>,
    #[serde(default)]
    pub stimulus: Vec<StimulusEvent>,
    #[serde(default)]
    pub vcd: Option<PathBuf>,
}

/// Periodic digital clock generator specification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockSpec {
    pub signal: String,
    pub period_fs: u64,
    pub high_fs: u64,
    #[serde(default)]
    pub start_fs: u64,
    #[serde(default)]
    pub initial_high: bool,
}

/// Timestamped digital stimulus event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StimulusEvent {
    pub at_fs: u64,
    pub signal: String,
    pub value: String,
}

/// Power domain rail bindings in the analog netlist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerDomainConfig {
    pub supply_net: String,
    pub ground_net: String,
    pub nominal_v: f64,
    #[serde(default = "default_collapsed_min_frac")]
    pub collapsed_min_frac: f64,
}

/// Connect Module direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeKindSpec {
    A2d,
    D2a,
    Bidir,
}

/// Policy for driving digital `X` onto an electrical node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownDriveMode {
    /// Default: release active drive (high-Z) and emit an explicit uncertainty diagnostic.
    #[default]
    HighZ,
    /// Optional pessimistic mode: pull softly to mid-rail and emit an explicit diagnostic.
    MidRail,
}

/// Single Connect Module bridge binding between analog net and digital port/bit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeSpec {
    pub bridge_id: String,
    pub kind: BridgeKindSpec,
    pub domain_id: String,
    pub analog_net: String,
    pub digital_port: String,
    #[serde(default)]
    pub bit_index: Option<i64>,
    #[serde(default = "default_v_hi_frac")]
    pub v_hi_frac: f64,
    #[serde(default = "default_v_lo_frac")]
    pub v_lo_frac: f64,
    #[serde(default)]
    pub t_delay_fs: u64,
    #[serde(default)]
    pub r_hi_resistor: Option<String>,
    #[serde(default)]
    pub r_lo_resistor: Option<String>,
    #[serde(default = "default_r_on_ohm")]
    pub r_on_ohm: f64,
    #[serde(default = "default_r_off_ohm")]
    pub r_off_ohm: f64,
    #[serde(default)]
    pub tr_fs: u64,
    #[serde(default)]
    pub tf_fs: u64,
    #[serde(default)]
    pub x_mode: UnknownDriveMode,
}

/// Runtime CLI overrides layered onto [`AmsRunConfig`].
#[derive(Clone, Debug, Default)]
pub struct RunOverrides {
    pub threads: Option<usize>,
    pub params: BTreeMap<String, String>,
    pub stop_time_fs: Option<u64>,
    pub crossing_tol_fs: Option<u64>,
    pub vcd_override: Option<PathBuf>,
    pub write_raw: bool,
    pub measure_wall: bool,
}

impl RunOverrides {
    pub fn with_default_outputs() -> Self {
        Self {
            write_raw: true,
            ..Self::default()
        }
    }
}

/// Resolve a potentially relative path against `base_dir`.
pub fn resolve_path(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

/// Structured error returned by `rusteda-ams`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmsError {
    pub code: &'static str,
    pub message: String,
}

impl AmsError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new("AMS_INVALID_INPUT", message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new("AMS_IO_ERROR", message)
    }

    pub fn analog(message: impl Into<String>) -> Self {
        Self::new("AMS_ANALOG_ERROR", message)
    }

    pub fn digital(message: impl Into<String>) -> Self {
        Self::new("AMS_DIGITAL_ERROR", message)
    }

    pub fn deadlock(message: impl Into<String>) -> Self {
        Self::new("AMS_DELTA_CYCLE_DEADLOCK", message)
    }
}

impl fmt::Display for AmsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for AmsError {}
