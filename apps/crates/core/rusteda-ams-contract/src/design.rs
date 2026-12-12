// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

pub const AMS_DESIGN_SCHEMA: &str = "rusteda.ams-design.v1";

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::schema(de, AMS_DESIGN_SCHEMA)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsDesignDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub top: String,
    pub pdk: Option<String>,
    pub corner: Option<String>,
    pub elec_rev: String,
    pub rtl_sources_sha256: Option<String>,
    pub bindings_sha256: String,
    pub cells: BTreeMap<String, AmsCellRecord>,
    pub instances: Vec<AmsInstanceRecord>,
    pub nets: Vec<AmsBitNetRecord>,
    pub power_domains: BTreeMap<String, PowerDomainRecord>,
    pub bridges: Vec<BridgeBindingRecord>,
}

impl AmsDesignDoc {
    pub fn canonical_json(&self) -> Vec<u8> {
        super::canonical_json(self).expect("AMS records have string keys")
    }

    /// Digest of the whole snapshot, including the producer's electrical revision.
    pub fn compute_sha256(&self) -> String {
        super::canonical_sha256(self).expect("AMS records have string keys")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsCellRecord {
    pub id: String,
    pub name: String,
    pub kind: CellKind,
    pub ports: Vec<AmsPortRecord>,
    pub views: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellKind {
    Analog,
    DigitalRtl,
    VerilogA,
    HardMacro,
    Mixed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsPortRecord {
    pub port_id: String,
    pub name: String,
    pub direction: PortDirection,
    pub discipline: Discipline,
    pub shape: PortShape,
    pub signed: bool,
    pub domain_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortDirection {
    Input,
    Output,
    Inout,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discipline {
    Electrical,
    Logic,
    Supply,
    Ground,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum PortShape {
    Scalar,
    Packed { left: i64, right: i64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsInstanceRecord {
    pub uid: String,
    pub refdes: String,
    pub hier_path: String,
    pub cell_id: String,
    pub view_selected: String,
    pub domain_id: Option<String>,
    pub params: BTreeMap<String, String>,
    pub testbench_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsBitNetRecord {
    pub name: String,
    pub bus_name: Option<String>,
    pub bit_index: Option<i64>,
    pub discipline: Discipline,
    pub domain_id: Option<String>,
    pub endpoints: Vec<AmsEndpoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmsEndpoint {
    /// None denotes a top-level port.
    pub uid: Option<String>,
    pub port_id: String,
    pub bit_index: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerDomainRecord {
    pub supply_net: String,
    pub ground_net: String,
    pub nominal_v: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeKind {
    A2d,
    D2a,
    Bidir,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeBindingRecord {
    pub bridge_id: String,
    pub kind: BridgeKind,
    pub analog_net: String,
    pub digital_signal: String,
    pub domain_id: String,
    pub params: BTreeMap<String, String>,
}
