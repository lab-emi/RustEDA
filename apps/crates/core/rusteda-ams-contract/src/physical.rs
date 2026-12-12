// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const MACRO_ABSTRACT_SCHEMA: &str = "rusteda.macro-abstract.v1";

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::schema(de, MACRO_ABSTRACT_SCHEMA)
}

fn default_dbu() -> u32 {
    1000
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroAbstractDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub master: String,
    pub pdk: String,
    #[serde(default = "default_dbu")]
    pub dbu_per_um: u32,
    pub source: AbstractSource,
    pub interface: MacroInterface,
    pub timing: MacroTimingStub,
    pub views: MacroViews,
    pub evidence: MacroEvidence,
    pub revs: MacroRevs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbstractSource {
    pub schem: String,
    pub elec_rev: String,
    pub layout: Option<String>,
    pub layout_rev: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroInterface {
    pub size_dbu: [i64; 2],
    pub orientations: Vec<String>,
    pub halo_dbu: [i64; 4],
    pub pins: Vec<AbstractPin>,
    pub obs: Vec<AbstractObs>,
    pub route_through: Vec<String>,
    pub estimator: Option<AreaEstimatorInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbstractPin {
    pub name: String,
    pub direction: String,
    #[serde(rename = "use")]
    pub pin_use: String,
    pub layer: String,
    pub rects_dbu: Vec<[i64; 4]>,
    pub edge: String,
    pub locked: bool,
    pub net_class: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbstractObs {
    pub layer: String,
    pub policy: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rects_dbu: Vec<[i64; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaEstimatorInfo {
    pub kind: String,
    pub k_route: f64,
    pub confidence_pct: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroTimingStub {
    pub model: String,
    pub pins: BTreeMap<String, PinTimingStub>,
    pub sdc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinTimingStub {
    pub cap_ff: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroViews {
    pub lef: Option<ArtifactRef>,
    pub lib: BTreeMap<String, ArtifactRef>,
    pub verilog: Option<ArtifactRef>,
    pub gds_real: Option<ArtifactRef>,
    pub gds_preview: Option<ArtifactRef>,
    pub cdl: Option<ArtifactRef>,
    pub pex_spice: Option<ArtifactRef>,
    pub spef: Option<ArtifactRef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroEvidence {
    pub contract: ContractEvidence,
    pub drc: CheckEvidence,
    pub lvs: CheckEvidence,
    pub pex: PexEvidence,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractEvidence {
    pub status: ContractStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface_rev: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractStatus {
    #[default]
    Unlocked,
    Locked,
    Conforming,
    Deviation,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckEvidence {
    pub status: CheckStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_rev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elec_rev: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    #[default]
    Unverified,
    Failing,
    Clean,
    Pass,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PexEvidence {
    pub status: PexStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_rev: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PexStatus {
    #[default]
    Absent,
    Unverified,
    Failing,
    Verified,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroRevs {
    pub interface_rev: String,
    pub body_rev: String,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum AbstractTier {
    Tier0Virtual,
    Tier1Contract,
    Tier2Draft,
    Tier3Signoff,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceDiff {
    pub outline_changed: bool,
    pub halo_changed: bool,
    pub pins_changed: bool,
    pub changed_pin_names: Vec<String>,
    pub obs_changed: bool,
    pub route_through_changed: bool,
    pub estimator_changed: bool,
    pub timing_changed: bool,
    pub identity_changed: bool,
}

impl InterfaceDiff {
    pub fn conforming(&self) -> bool {
        !(self.outline_changed
            || self.halo_changed
            || self.pins_changed
            || self.obs_changed
            || self.route_through_changed
            || self.estimator_changed
            || self.timing_changed
            || self.identity_changed)
    }
}

/// Also used by importers that only have a physical interface, without a body.
pub fn interface_revision(
    master: &str,
    pdk: &str,
    dbu_per_um: u32,
    interface: &MacroInterface,
    timing: &MacroTimingStub,
) -> String {
    super::canonical_sha256(&json!({
        "master": master, "pdk": pdk, "dbu_per_um": dbu_per_um,
        "interface": interface, "timing": timing
    }))
    .expect("interface has string keys")
}

impl MacroAbstractDoc {
    pub fn compute_interface_rev(&self) -> String {
        interface_revision(
            &self.master,
            &self.pdk,
            self.dbu_per_um,
            &self.interface,
            &self.timing,
        )
    }

    pub fn compute_body_rev(&self) -> String {
        super::canonical_sha256(&json!({
            "gds_real": self.views.gds_real, "cdl": self.views.cdl,
            "pex_spice": self.views.pex_spice, "spef": self.views.spef
        }))
        .expect("body has string keys")
    }

    pub fn refresh_revs(&mut self) {
        self.revs.interface_rev = self.compute_interface_rev();
        self.revs.body_rev = self.compute_body_rev();
    }

    pub fn derived_tier(&self) -> AbstractTier {
        if self.signoff_blockers().is_empty() {
            AbstractTier::Tier3Signoff
        } else if self.views.gds_real.is_some() && self.source.layout_rev.is_some() {
            AbstractTier::Tier2Draft
        } else if self.views.gds_real.is_none()
            && self.evidence.contract.status == ContractStatus::Locked
            && self.evidence.contract.interface_rev.as_ref() == Some(&self.revs.interface_rev)
            && self.revs.interface_rev == self.compute_interface_rev()
            && self.interface.pins.iter().all(|pin| pin.locked)
        {
            AbstractTier::Tier1Contract
        } else {
            AbstractTier::Tier0Virtual
        }
    }

    /// The single source of truth for Tier 3. Missing revisions cannot match each other.
    pub fn signoff_blockers(&self) -> Vec<String> {
        let mut blockers = Vec::new();
        let e = &self.evidence;
        let layout = self.source.layout_rev.as_deref().filter(|s| !s.is_empty());
        if self.views.gds_real.is_none() {
            blockers.push("missing real GDS".into());
        }
        if e.contract.status == ContractStatus::Deviation {
            blockers.push("interface contract deviation".into());
        }
        for (name, passed, revision) in [
            ("drc", e.drc.status == CheckStatus::Clean, &e.drc.layout_rev),
            ("lvs", e.lvs.status == CheckStatus::Pass, &e.lvs.layout_rev),
            (
                "pex",
                e.pex.status == PexStatus::Verified,
                &e.pex.layout_rev,
            ),
        ] {
            if !passed {
                blockers.push(format!("{name} status is not passing"));
            }
            if layout.is_none() || layout != revision.as_deref() {
                blockers.push(format!("{name} layout_rev missing or stale"));
            }
        }
        if self.source.elec_rev.is_empty() || e.lvs.elec_rev.as_ref() != Some(&self.source.elec_rev)
        {
            blockers.push("lvs elec_rev missing or stale".into());
        }
        blockers
    }

    pub fn interface_diff(&self, other: &Self) -> InterfaceDiff {
        let (a, b) = (&self.interface, &other.interface);
        fn by_name(pins: &[AbstractPin]) -> BTreeMap<&str, Vec<&AbstractPin>> {
            let mut result = BTreeMap::<_, Vec<_>>::new();
            for pin in pins {
                result.entry(pin.name.as_str()).or_default().push(pin);
            }
            result
        }
        let (before, after) = (by_name(&a.pins), by_name(&b.pins));
        let changed_pin_names = before
            .keys()
            .chain(after.keys())
            .copied()
            .filter(|name| before.get(name) != after.get(name))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect();
        InterfaceDiff {
            outline_changed: a.size_dbu != b.size_dbu || a.orientations != b.orientations,
            halo_changed: a.halo_dbu != b.halo_dbu,
            pins_changed: a.pins != b.pins,
            changed_pin_names,
            obs_changed: a.obs != b.obs,
            route_through_changed: a.route_through != b.route_through,
            estimator_changed: a.estimator != b.estimator,
            timing_changed: self.timing != other.timing,
            identity_changed: self.master != other.master
                || self.pdk != other.pdk
                || self.dbu_per_um != other.dbu_per_um,
        }
    }
}
