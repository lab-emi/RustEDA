// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Project file-backed and explicit macros onto the same planning inputs. Keep the
//! original documents pinned for mutation checks, outside the recipe projection.
use super::{
    BTreeMap, Design, Error, Graph, Path, PathBuf, ResourceLimits, Result, checks, design, storage,
};
use rusteda_ams_contract::{
    AbstractPin, AbstractTier, ArtifactRef, MacroAbstractDoc, MacroInterface, MacroTimingStub,
    interface_revision,
};
use serde_json::{Value, json};

pub(in crate::design_flow) const UNRESOLVED: &str = "RSCHEM_VIRTUAL_MACRO_UNRESOLVED";

#[derive(Default)]
pub(in crate::design_flow) struct MacroInputs {
    pub manifests: BTreeMap<PathBuf, String>,
    pub interfaces: BTreeMap<String, String>,
    pub bodies: BTreeMap<String, String>,
    pub unresolved: BTreeMap<String, AbstractTier>,
    pub preview: bool,
    pub verilog: Vec<PathBuf>,
    pub shells: Vec<PathBuf>,
    pub analog: BTreeMap<String, std::collections::BTreeSet<String>>,
    pub supplies: BTreeMap<String, String>,
    pub untimed: BTreeMap<String, &'static str>,
    pub cdl: Vec<PathBuf>,
    pub plan_key: Option<String>,
    // Expected artifact digests are checked against the pinned file identities.
    expected: BTreeMap<PathBuf, String>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("DESIGN_MACRO_ABSTRACT", message)
}

impl MacroInputs {
    fn artifact(&mut self, root: &Path, view: &ArtifactRef) -> Result<PathBuf> {
        let path = design::resolve(root, Path::new(&view.path))?;
        let sha = view.sha256.strip_prefix("sha256:").unwrap_or(&view.sha256);
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid(format!("invalid SHA-256 for {}", path.display())));
        }
        let sha = sha.to_ascii_lowercase();
        if self
            .expected
            .insert(path.clone(), sha.clone())
            .is_some_and(|prev| prev != sha)
        {
            return Err(invalid(format!(
                "conflicting SHA-256 for {}",
                path.display()
            )));
        }
        Ok(path)
    }

    pub(super) fn resolve(
        design: &mut Design,
        base: &Path,
        dbu: u32,
        bounds: &ResourceLimits,
        lefs: &mut Vec<PathBuf>,
        gds: &mut Vec<PathBuf>,
        liberty: &mut BTreeMap<&str, Vec<PathBuf>>,
    ) -> Result<Self> {
        let mut result = Self::default();
        if design.macros.is_empty() {
            return Ok(result);
        }
        let mut can_preview = design.provisional;
        for spec in &mut design.macros {
            let Some(manifest) = &spec.abstract_manifest else {
                // All three explicit paths are required by Design::validate.
                let (Some(lef), Some(body), Some(tt)) = (&spec.lef, &spec.gds, &spec.liberty)
                else {
                    return Err(invalid("incomplete explicit macro views"));
                };
                let lef = design::resolve(base, lef)?;
                let rev = legacy_interface(&lef, &spec.master, design.pdk.name(), dbu, bounds)?;
                result.interfaces.insert(spec.master.clone(), rev);
                lefs.push(lef);
                gds.push(design::resolve(base, body)?);
                if let Some(cdl) = &spec.cdl {
                    result.cdl.push(design::resolve(base, Path::new(cdl))?);
                }
                for (corner, p) in [
                    ("tt", tt),
                    ("ss", spec.liberty_ss.as_ref().unwrap_or(tt)),
                    ("ff", spec.liberty_ff.as_ref().unwrap_or(tt)),
                ] {
                    liberty
                        .entry(corner)
                        .or_default()
                        .push(design::resolve(base, p)?);
                }
                continue;
            };
            let path = design::resolve(base, manifest)?;
            let bytes = design::read_bytes(&path, bounds.max_text_bytes)?;
            let doc: MacroAbstractDoc = serde_json::from_slice(&bytes)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
            result.manifests.insert(path.clone(), storage::sha(&bytes));
            let root = path
                .parent()
                .ok_or_else(|| invalid("missing manifest directory"))?;
            if !design::identifier(&doc.master)
                || (!spec.master.is_empty() && spec.master != doc.master)
                || doc.pdk != design.pdk.name()
                || doc.dbu_per_um == 0
            {
                return Err(invalid(format!(
                    "master, PDK or DBU mismatch in {}",
                    path.display()
                )));
            }
            if doc.revs.interface_rev != doc.compute_interface_rev()
                || doc.revs.body_rev != doc.compute_body_rev()
            {
                return Err(invalid(format!(
                    "stale revision digest in {}",
                    path.display()
                )));
            }
            spec.master.clone_from(&doc.master);
            for pin in &doc.interface.pins {
                match pin.pin_use.as_str() {
                    "ANALOG" => {
                        if doc.timing.model == "stub" {
                            result.untimed.insert(
                                format!("{}.{}", doc.master, pin.name),
                                "unconstrained (analog boundary)",
                            );
                        }
                        let base = pin.name.split('[').next().unwrap_or(&pin.name);
                        result
                            .analog
                            .entry(doc.master.clone())
                            .or_default()
                            .insert(base.into());
                    }
                    "POWER" | "GROUND" if doc.timing.model == "stub" => {
                        let previous = result
                            .supplies
                            .insert(pin.name.clone(), pin.pin_use.clone());
                        if previous.is_some_and(|old| old != pin.pin_use) {
                            return Err(invalid(format!("conflicting supply {}", pin.name)));
                        }
                    }
                    _ => {}
                }
            }
            let views = &doc.views;
            let lef = views
                .lef
                .as_ref()
                .ok_or_else(|| invalid(format!("{} lacks LEF", doc.master)))?;
            lefs.push(result.artifact(root, lef)?);
            let tt = views
                .lib
                .get("tt")
                .ok_or_else(|| invalid(format!("{} lacks tt Liberty", doc.master)))?;
            for corner in super::steps::CORNERS {
                let lib = views.lib.get(corner).unwrap_or(tt);
                liberty
                    .entry(corner)
                    .or_default()
                    .push(result.artifact(root, lib)?);
            }
            if let Some(view) = &views.verilog {
                let verilog = result.artifact(root, view)?;
                if doc.timing.model == "stub" {
                    result.shells.push(verilog.clone());
                }
                result.verilog.push(verilog);
            }
            if let Some(view) = &views.cdl {
                let cdl = result.artifact(root, view)?;
                result.cdl.push(cdl);
            }
            let tier = doc.derived_tier();
            let body = if tier == AbstractTier::Tier3Signoff {
                views.gds_real.as_ref()
            } else {
                result.unresolved.insert(doc.master.clone(), tier);
                can_preview &= views.gds_preview.is_some();
                if design.provisional {
                    views.gds_preview.as_ref()
                } else {
                    views.gds_real.as_ref()
                }
            };
            if let Some(view) = body {
                gds.push(result.artifact(root, view)?);
            }
            result
                .interfaces
                .insert(doc.master.clone(), doc.revs.interface_rev);
            result.bodies.insert(doc.master, doc.revs.body_rev);
        }
        // Check for duplicates after filling in omitted master names.
        design.validate_config()?;
        result.preview = can_preview && !result.unresolved.is_empty();
        let mut planning = design.clone();
        planning.provisional = false;
        for spec in &mut planning.macros {
            // Paths and bytes of LEF/Liberty are already normal inputs to their consumers.
            spec.abstract_manifest = None;
            spec.lef = None;
            spec.liberty = None;
            spec.liberty_ss = None;
            spec.liberty_ff = None;
            spec.gds = None;
            spec.cdl = None;
        }
        result.plan_key = Some(storage::key((&planning, &result.interfaces))?);
        Ok(result)
    }

    pub(super) fn verify_digest(&self, path: &Path, digest: &str) -> Result<()> {
        if self
            .manifests
            .get(path)
            .or_else(|| self.expected.get(path))
            .is_some_and(|s| s != digest)
        {
            return Err(invalid(format!("SHA-256 mismatch for {}", path.display())));
        }
        Ok(())
    }

    pub fn blocked(&self, step: &str) -> bool {
        !self.preview && !self.unresolved.is_empty() && Self::requires_body(step)
    }

    pub fn requires_body(step: &str) -> bool {
        matches!(
            step,
            "gds_bundle"
                | "export_gds"
                | "drc_main"
                | "drc_antenna"
                | "check_latchup"
                | "lvs"
                | "referee"
        )
    }

    pub fn diagnostic(&self) -> Error {
        let list = self
            .unresolved
            .iter()
            .map(|(master, tier)| format!("{master} ({tier:?})"))
            .collect::<Vec<_>>()
            .join(", ");
        Error::new(UNRESOLVED, format!("unresolved macro bodies: {list}"))
    }

    pub fn annotate(&self, report: &mut Value) {
        if !self.unresolved.is_empty() {
            report["unresolved_macros"] = json!(self.unresolved);
        }
        if !self.untimed.is_empty() {
            report["untimed_pins"] = json!(self.untimed);
        }
        if self.preview {
            report["provisional_virtual_macros"] = json!(self.unresolved);
        }
    }
}

impl Graph {
    pub fn gds_name(&self) -> &'static str {
        if self.macros.preview {
            "provisional.gds"
        } else {
            "design.gds"
        }
    }
}

/// Legacy Liberty/LEF are authoritative. Project the outline and named ports
/// exposed by the existing parser, without inventing layer, edge or net-class
/// constraints. All additional LEF detail is covered by the file identity.
fn legacy_interface(
    path: &Path,
    master: &str,
    pdk: &str,
    dbu: u32,
    bounds: &ResourceLimits,
) -> Result<String> {
    let lef = checks::lef::parse(&design::read_text(path, bounds)?, bounds)?;
    let cell = lef
        .masters
        .get(master)
        .ok_or_else(|| Error::new("MACRO_LEF", format!("LEF lacks {master}")))?;
    let size = cell
        .size
        .ok_or_else(|| Error::new("MACRO_LEF", format!("{master} lacks SIZE")))?;
    let units = |v: f64| (v * f64::from(dbu)).round() as i64;
    let interface = MacroInterface {
        size_dbu: size.map(units),
        orientations: vec!["N".into(), "FS".into()],
        pins: cell
            .pins
            .iter()
            .map(|pin| AbstractPin {
                name: pin.name.clone(),
                direction: pin
                    .direction
                    .map(|d| format!("{d:?}").to_uppercase())
                    .unwrap_or_default(),
                pin_use: if pin.supply {
                    String::new()
                } else {
                    "SIGNAL".into()
                },
                rects_dbu: pin.bbox.map(|rect| rect.map(units)).into_iter().collect(),
                locked: true,
                layer: String::new(),
                edge: String::new(),
                net_class: String::new(),
            })
            .collect(),
        ..Default::default()
    };
    let timing = MacroTimingStub {
        model: "liberty".into(),
        ..Default::default()
    };
    Ok(interface_revision(master, pdk, dbu, &interface, &timing))
}
