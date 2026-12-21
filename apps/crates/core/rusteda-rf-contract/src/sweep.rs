// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use crate::ComplexGamma;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// Schema identifier for `.step`, `Pin` sweep, `.loadpull`, and `.sourcepull` results.
pub const RF_SWEEP_SCHEMA: &str = "rusteda.rf-sweep.v1";

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::deserialize_schema(de, RF_SWEEP_SCHEMA)
}

/// Complete RF sweep / load-pull dataset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfSweepDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub kind: RfSweepKind,
    pub design: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    pub axes: RfSweepAxes,
    #[serde(default)]
    pub points: Vec<RfSweepPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimum: Option<RfSweepOptimum>,
    #[serde(default)]
    pub artifact_digests: BTreeMap<String, String>,
}

impl RfSweepDoc {
    pub fn canonical_sha256(&self) -> serde_json::Result<String> {
        super::canonical_sha256(self)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.design.trim().is_empty() {
            return Err("rf-sweep has empty design name".into());
        }
        for (idx, pt) in self.points.iter().enumerate() {
            if !pt.freq_hz.is_finite() || pt.freq_hz < 0.0 {
                return Err(format!(
                    "sweep point {idx} has invalid freq_hz {}",
                    pt.freq_hz
                ));
            }
            if let Some(gamma) = pt.gamma_load
                && !gamma.is_passive()
            {
                return Err(format!(
                    "sweep point {idx} has non-passive gamma_load {:?}",
                    gamma
                ));
            }
            if let Some(gamma) = pt.gamma_source
                && !gamma.is_passive()
            {
                return Err(format!(
                    "sweep point {idx} has non-passive gamma_source {:?}",
                    gamma
                ));
            }
        }
        Ok(())
    }
}

/// Category of RF sweep stored in [`RfSweepDoc`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RfSweepKind {
    ParamStep,
    PowerSweep,
    LoadPull,
    SourcePull,
    TwoTone,
}

/// Declared sweep axes (empty lists indicate fixed/un-swept dimensions).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfSweepAxes {
    #[serde(default)]
    pub pin_dbm: Vec<f64>,
    #[serde(default)]
    pub freq_hz: Vec<f64>,
    #[serde(default)]
    pub gamma_load: Vec<ComplexGamma>,
    #[serde(default)]
    pub gamma_source: Vec<ComplexGamma>,
    #[serde(default)]
    pub gamma_harmonics: BTreeMap<u32, Vec<ComplexGamma>>,
    #[serde(default)]
    pub params: BTreeMap<String, Vec<f64>>,
    #[serde(default)]
    pub temp_c: Vec<f64>,
    #[serde(default)]
    pub corners: Vec<String>,
}

/// Single evaluated operating point in an RF sweep or load-pull grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfSweepPoint {
    pub freq_hz: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_dbm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_load: Option<ComplexGamma>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_source: Option<ComplexGamma>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gamma_harmonics: BTreeMap<u32, ComplexGamma>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    pub converged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pout_dbm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_delivered_dbm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gt_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gp_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdc_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub de_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pae_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub am_pm_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harmonics: Vec<HarmonicEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imd3_dbc: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_dt_k: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soa_violations: Vec<SoaViolation>,
}

/// Output power/phase at harmonic `order`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarmonicEntry {
    pub order: u32,
    pub pout_dbm: f64,
    pub phase_deg: f64,
}

/// Safe-operating-area violation flagged by `RustSpice`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoaViolation {
    pub device: String,
    pub model: String,
    pub rule: String,
    pub severity: SoaSeverity,
    pub measured: f64,
    pub limit: f64,
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_deg_or_time_s: Option<f64>,
}

/// Severity of an [`SoaViolation`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoaSeverity {
    Warning,
    Error,
}

/// Summary optima extracted from a load-pull / source-pull sweep.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfSweepOptimum {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_pae_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_opt_pae: Option<ComplexGamma>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_pout_dbm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_opt_pout: Option<ComplexGamma>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_opt_gain: Option<ComplexGamma>,
}
