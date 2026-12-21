// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use crate::ComplexOhm;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

/// Schema identifier for `RustLayout` / cross-tool EM port & region definitions.
pub const EM_PORT_SCHEMA: &str = "rusteda.em-port.v1";

/// Schema identifier consumed by `rustems solve --ports`.
pub const RUSTEMS_PORTS_SCHEMA: &str = "rustems.ports.v1";

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::deserialize_schema(de, EM_PORT_SCHEMA)
}

/// Versioned collection of EM regions and ports for a layout cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmPortDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub cell: String,
    pub pdk: String,
    pub dbu_per_micron: i64,
    #[serde(default)]
    pub regions: Vec<EmRegion>,
    #[serde(default)]
    pub ports: Vec<EmPort>,
}

impl EmPortDoc {
    pub fn canonical_sha256(&self) -> serde_json::Result<String> {
        super::canonical_sha256(self)
    }

    /// Validates structural invariants (unique IDs/names, positive DBU, finite `Re(z0) > 0`,
    /// valid differential partner links, and valid region references).
    pub fn validate(&self) -> Result<(), String> {
        if self.cell.trim().is_empty() {
            return Err("em-port document has empty cell name".into());
        }
        if self.pdk.trim().is_empty() {
            return Err("em-port document has empty pdk".into());
        }
        if self.dbu_per_micron <= 0 {
            return Err(format!(
                "dbu_per_micron must be positive, got {}",
                self.dbu_per_micron
            ));
        }

        let mut region_ids = BTreeSet::new();
        for region in &self.regions {
            if region.id.trim().is_empty() {
                return Err("em region id must be non-empty".into());
            }
            if !region_ids.insert(region.id.as_str()) {
                return Err(format!("duplicate em region id `{}`", region.id));
            }
            if !region.f_start_ghz.is_finite()
                || !region.f_stop_ghz.is_finite()
                || region.f_start_ghz < 0.0
                || region.f_stop_ghz <= region.f_start_ghz
            {
                return Err(format!(
                    "region `{}` has invalid frequency range {}..{} GHz",
                    region.id, region.f_start_ghz, region.f_stop_ghz
                ));
            }
            if region.points == 0 {
                return Err(format!(
                    "region `{}` must request at least 1 point",
                    region.id
                ));
            }
            if region.halo_nm < 0 {
                return Err(format!(
                    "region `{}` halo_nm must be non-negative, got {}",
                    region.id, region.halo_nm
                ));
            }
            region.geometry.validate(&region.id)?;
        }

        let mut port_names = BTreeSet::new();
        for port in &self.ports {
            if port.name.trim().is_empty() {
                return Err("em port name must be non-empty".into());
            }
            if !port_names.insert(port.name.as_str()) {
                return Err(format!("duplicate em port `{}`", port.name));
            }
            if !region_ids.is_empty() && !region_ids.contains(port.region_id.as_str()) {
                return Err(format!(
                    "port `{}` references unknown region `{}`",
                    port.name, port.region_id
                ));
            }
            if !port.z0_ohm.is_valid_port_z0() {
                return Err(format!(
                    "port `{}` has invalid z0_ohm {:?}",
                    port.name, port.z0_ohm
                ));
            }
            port.positive.validate(&port.name, "positive")?;
            if let Some(neg) = &port.negative {
                neg.validate(&port.name, "negative")?;
            }
            if port.kind == EmPortKind::Differential && port.pair_port.is_none() {
                return Err(format!(
                    "differential port `{}` must specify `pair_port`",
                    port.name
                ));
            }
        }

        for port in &self.ports {
            if let Some(partner) = &port.pair_port {
                if partner == &port.name {
                    return Err(format!("port `{}` cannot pair with itself", port.name));
                }
                if !port_names.contains(partner.as_str()) {
                    return Err(format!(
                        "port `{}` references unknown pair_port `{partner}`",
                        port.name
                    ));
                }
            }
        }

        Ok(())
    }

    /// Compiles ports for `region_id` (or all ports if `None`) into a deterministic
    /// `rustems.ports.v1` JSON value.
    pub fn to_rustems_ports_json(
        &self,
        region_id: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        self.validate()?;
        let dbu_per_mm = (self.dbu_per_micron as f64) * 1000.0;
        let nm_per_dbu = 1000.0 / (self.dbu_per_micron as f64);

        let mut compiled = Vec::new();
        for port in &self.ports {
            if region_id.is_some_and(|rid| port.region_id != rid) {
                continue;
            }
            let kind_str = match port.kind {
                EmPortKind::Edge => "edge",
                EmPortKind::Differential => "differential",
                EmPortKind::CoCalibratedInternal => "co_calibrated_internal",
                EmPortKind::LumpedGap => "lumped_gap",
            };
            let mut obj = serde_json::Map::new();
            obj.insert("name".into(), port.name.clone().into());
            obj.insert("kind".into(), kind_str.into());
            obj.insert("z0_ohm".into(), port.z0_ohm.re().into());
            if port.z0_ohm.im() != 0.0 {
                obj.insert(
                    "z0_complex_ohm".into(),
                    serde_json::json!([port.z0_ohm.re(), port.z0_ohm.im()]),
                );
            }
            obj.insert(
                "positive".into(),
                port.positive.to_rustems_terminal(dbu_per_mm, nm_per_dbu),
            );
            if let Some(neg) = &port.negative {
                obj.insert(
                    "negative".into(),
                    neg.to_rustems_terminal(dbu_per_mm, nm_per_dbu),
                );
            }
            if let Some(partner) = &port.pair_port {
                obj.insert("pair_port".into(), partner.clone().into());
            }
            if let Some(pin) = &port.schematic_pin {
                obj.insert("schematic_pin".into(), pin.clone().into());
            }
            compiled.push(serde_json::Value::Object(obj));
        }

        Ok(serde_json::json!({
            "schema": RUSTEMS_PORTS_SCHEMA,
            "ports": compiled,
        }))
    }
}

/// EM extraction region attached to a layout cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmRegion {
    pub id: String,
    pub cell_name: String,
    pub geometry: EmRegionGeometry,
    #[serde(default)]
    pub halo_nm: i64,
    #[serde(default)]
    pub tier: EmSolverTier,
    pub f_start_ghz: f64,
    pub f_stop_ghz: f64,
    pub points: u32,
    #[serde(default = "default_true")]
    pub afs: bool,
    #[serde(default = "default_true")]
    pub include_dc: bool,
    #[serde(default)]
    pub keep_layers: Vec<String>,
    #[serde(default)]
    pub fill_policy: EmFillPolicy,
}

const fn default_true() -> bool {
    true
}

/// Exact integer-DBU boundary for an [`EmRegion`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EmRegionGeometry {
    /// Whole cell master (plus optional halo).
    CellBounds,
    /// Axis-aligned bounding box `[x0, y0, x1, y1]` in DBU.
    BboxDbu { rect: [i64; 4] },
    /// Closed polygon vertex list `[[x, y], ...]` in DBU.
    PolygonDbu { points: Vec<[i64; 2]> },
}

impl EmRegionGeometry {
    fn validate(&self, region_id: &str) -> Result<(), String> {
        match self {
            Self::CellBounds => Ok(()),
            Self::BboxDbu {
                rect: [x0, y0, x1, y1],
            } => {
                if x1 <= x0 || y1 <= y0 {
                    return Err(format!(
                        "region `{region_id}` has degenerate bbox [{x0}, {y0}, {x1}, {y1}]"
                    ));
                }
                Ok(())
            }
            Self::PolygonDbu { points } => {
                if points.len() < 3 {
                    return Err(format!(
                        "region `{region_id}` polygon requires at least 3 vertices"
                    ));
                }
                Ok(())
            }
        }
    }
}

/// `RustEMS` solver tier selector.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmSolverTier {
    #[default]
    Auto,
    Peec,
    FullWave,
}

/// Dummy-fill handling policy inside an [`EmRegion`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmFillPolicy {
    /// Enforce `noMetFiller` exclusion markers (default for high-Q inductors/transformers).
    #[default]
    Exclude,
    /// Include drawn filler shapes during EM solve.
    Include,
    /// Ignore filler shapes without failing if `noMetFiller` is absent.
    Ignore,
}

/// Single EM port definition inside `.rlayout` / `rusteda.em-port.v1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmPort {
    pub name: String,
    pub region_id: String,
    #[serde(default)]
    pub kind: EmPortKind,
    #[serde(default)]
    pub z0_ohm: ComplexOhm,
    pub positive: EmPortEdge,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative: Option<EmPortEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_net: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_port: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schematic_pin: Option<String>,
}

/// Supported EM port excitation geometries.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmPortKind {
    #[default]
    Edge,
    Differential,
    CoCalibratedInternal,
    LumpedGap,
}

/// Directed edge segment `[x0, y0, x1, y1]` in exact integer DBU on a named stackup layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmPortEdge {
    pub layer: String,
    /// Edge endpoints `[x0, y0, x1, y1]` in DBU.
    pub edge_dbu: [i64; 4],
    /// Outward propagation direction in degrees.
    pub dir_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
}

impl EmPortEdge {
    fn validate(&self, port_name: &str, side: &str) -> Result<(), String> {
        if self.layer.trim().is_empty() {
            return Err(format!(
                "port `{port_name}` {side} terminal has empty layer"
            ));
        }
        let [x0, y0, x1, y1] = self.edge_dbu;
        if x0 == x1 && y0 == y1 {
            return Err(format!(
                "port `{port_name}` {side} terminal has zero-length edge_dbu"
            ));
        }
        if !self.dir_deg.is_finite() {
            return Err(format!(
                "port `{port_name}` {side} terminal has non-finite dir_deg"
            ));
        }
        Ok(())
    }

    fn to_rustems_terminal(&self, dbu_per_mm: f64, nm_per_dbu: f64) -> serde_json::Value {
        let [x0, y0, x1, y1] = self.edge_dbu;
        let cx_dbu = 0.5 * ((x0 as f64) + (x1 as f64));
        let cy_dbu = 0.5 * ((y0 as f64) + (y1 as f64));
        let width_dbu = (((x1 - x0) as f64).hypot((y1 - y0) as f64)).max(0.0);
        let mut obj = serde_json::Map::new();
        obj.insert("mode".into(), "coordinate".into());
        obj.insert("layer".into(), self.layer.clone().into());
        obj.insert("x_mm".into(), (cx_dbu / dbu_per_mm).into());
        obj.insert("y_mm".into(), (cy_dbu / dbu_per_mm).into());
        obj.insert("width_mm".into(), (width_dbu / dbu_per_mm).into());
        obj.insert(
            "edge_nm".into(),
            serde_json::json!([
                ((x0 as f64) * nm_per_dbu).round() as i64,
                ((y0 as f64) * nm_per_dbu).round() as i64,
                ((x1 as f64) * nm_per_dbu).round() as i64,
                ((y1 as f64) * nm_per_dbu).round() as i64,
            ]),
        );
        obj.insert("direction_deg".into(), self.dir_deg.into());
        if let Some(net) = &self.net {
            obj.insert("net".into(), net.clone().into());
        }
        serde_json::Value::Object(obj)
    }
}
