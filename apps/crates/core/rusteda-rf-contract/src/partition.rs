// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use crate::{EmFillPolicy, EmPort, EmRegionGeometry, EmSolverTier};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

/// Schema identifier for unified Layout+EM partition specifications and receipts.
pub const RF_PARTITION_SCHEMA: &str = "rusteda.rf-partition.v1";

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::deserialize_schema(de, RF_PARTITION_SCHEMA)
}

/// Partitioning contract governing `rusteda rf-extract` (active PEX vs passive EM).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfPartitionDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub pdk: String,
    /// Single pinned PDK snapshot digest (prevents mixing `.lib` and `.osdi` across snapshots).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdk_snapshot_sha256: Option<String>,
    pub top_cell: String,
    pub mode: RfPartitionMode,
    #[serde(default)]
    pub em_regions: Vec<RfEmRegionBinding>,
    /// Cell names passed to `rustrcx extract-gds --cut`.
    #[serde(default)]
    pub rcx_cut_cells: Vec<String>,
    /// Optional dummy-fill exclusion marker layers (`L/D` strings, e.g. `134/23`).
    #[serde(default)]
    pub fill_exclusion_layers: Vec<String>,
    /// Populated by `rusteda rf-extract` after verifying zero EM/PEX overlap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub double_count_receipt: Option<DoubleCountReceipt>,
    /// Output artifact paths & digests written by `rusteda rf-extract`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_receipt: Option<RfExtractReceipt>,
}

impl RfPartitionDoc {
    pub fn canonical_sha256(&self) -> serde_json::Result<String> {
        super::canonical_sha256(self)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.pdk.trim().is_empty() {
            return Err("rf-partition has empty pdk".into());
        }
        if self.top_cell.trim().is_empty() {
            return Err("rf-partition has empty top_cell".into());
        }
        let mut region_ids = BTreeSet::new();
        let mut cdl_masters = BTreeSet::new();
        for reg in &self.em_regions {
            if reg.id.trim().is_empty() || reg.cell_name.trim().is_empty() {
                return Err("rf-partition em_region id and cell_name must be non-empty".into());
            }
            if !region_ids.insert(reg.id.as_str()) {
                return Err(format!("duplicate rf-partition region `{}`", reg.id));
            }
            if reg.cdl_master.trim().is_empty() {
                return Err(format!("region `{}` has empty cdl_master", reg.id));
            }
            if !cdl_masters.insert(reg.cdl_master.as_str()) {
                return Err(format!(
                    "duplicate cdl_master `{}` across distinct EM regions",
                    reg.cdl_master
                ));
            }
            if !reg.f_start_ghz.is_finite()
                || !reg.f_stop_ghz.is_finite()
                || reg.f_start_ghz < 0.0
                || reg.f_stop_ghz <= reg.f_start_ghz
                || reg.points == 0
            {
                return Err(format!("region `{}` has invalid sweep", reg.id));
            }
            if reg.cut_in_rcx && !self.rcx_cut_cells.iter().any(|c| c == &reg.cell_name) {
                return Err(format!(
                    "region `{}` sets cut_in_rcx=true but `{}` is missing from rcx_cut_cells",
                    reg.id, reg.cell_name
                ));
            }
            for port in &reg.ports {
                if !port.z0_ohm.is_valid_port_z0() {
                    return Err(format!(
                        "region `{}` port `{}` has invalid z0_ohm",
                        reg.id, port.name
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Strategy for extracting multiple passive EM regions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RfPartitionMode {
    /// Extract each EM region master independently and stitch at the circuit boundary.
    PerBlock,
    /// Extract all passive regions + thick-metal interconnect together with co-calibrated
    /// internal ports (captures IMN-OMN-balun-pad magnetic/capacitive crosstalk).
    CoupledPassiveNetwork,
}

/// Binding of one EM region master cell between layout, `RustEMS`, `RustRCX`, and CDL/LVS.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfEmRegionBinding {
    pub id: String,
    pub cell_name: String,
    #[serde(default)]
    pub instance_names: Vec<String>,
    pub geometry: EmRegionGeometry,
    #[serde(default = "default_true")]
    pub cut_in_rcx: bool,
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
    pub fill_policy: EmFillPolicy,
    #[serde(default)]
    pub ports: Vec<EmPort>,
    /// Unique CDL master subcircuit name used by `RustSchem` and `RustLVS`.
    pub cdl_master: String,
}

const fn default_true() -> bool {
    true
}

/// Cryptographic proof that no layout geometry is counted in both EM and PEX.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoubleCountReceipt {
    pub overlapping_shapes: u64,
    pub excluded_rcx_shapes: u64,
    pub cut_cells_verified: bool,
    pub pin_bijection_ok: bool,
    pub no_met_filler_ok: bool,
    #[serde(default)]
    pub bijections: Vec<EmPortBijection>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl DoubleCountReceipt {
    pub fn is_clean(&self) -> bool {
        self.overlapping_shapes == 0 && self.cut_cells_verified && self.pin_bijection_ok
    }
}

/// Explicit 1-to-1 pin correspondence between schematic CDL, `RustRCX` cut stub, and `RustEMS`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmPortBijection {
    pub region_id: String,
    pub em_port: String,
    pub rcx_pin: String,
    pub schematic_pin: String,
}

/// Output summary written by `rusteda rf-extract`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfExtractReceipt {
    pub schematic_elec_rev: String,
    pub layout_rev: String,
    pub active_pex_spice: String,
    pub freq_domain_netlist: String,
    pub time_domain_netlist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stitched_touchstone: Option<String>,
    pub lvs_clean: bool,
    pub em_cache_hits: u32,
    pub em_cache_misses: u32,
}
