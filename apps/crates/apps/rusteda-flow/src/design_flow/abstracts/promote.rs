// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Promote a virtual or draft macro abstract to Tier 2 (draft) or Tier 3 (signoff)
//! by attaching real physical/verification artifacts and binding revision-locked evidence.
#![deny(unsafe_code)]

use super::{MAX_BYTES, invalid, load, status};
use crate::{
    checks::lef,
    design::{ResourceLimits, read_bytes, read_text},
    design_flow::{native_process, storage},
    engine,
    error::{Error, Result},
    process::ProcessLimits,
};
use clap::ValueEnum;
use rusteda_ams_contract::{
    ArtifactRef, CheckEvidence, CheckStatus, ContractEvidence, ContractStatus, MacroAbstractDoc,
    PexEvidence, PexStatus,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const MAX_GDS_BYTES: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub(super) enum DrcArg {
    Clean,
    Failing,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub(super) enum LvsArg {
    Pass,
    Failing,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub(super) enum PexArg {
    Verified,
    Failing,
    Unverified,
    Absent,
}

#[derive(clap::Args)]
pub(super) struct Promote {
    /// Path to the macro `abstract.json` manifest to promote.
    pub manifest: PathBuf,
    /// Optional `.rlayout` or `.gds` layout source.
    #[arg(long)]
    pub layout: Option<PathBuf>,
    /// Real physical GDSII stream for the macro body.
    #[arg(long)]
    pub gds: Option<PathBuf>,
    /// Schematic CDL/SPICE netlist for the macro master.
    #[arg(long)]
    pub cdl: Option<PathBuf>,
    /// Optional real LEF exported from the layout for interface contract checking.
    #[arg(long)]
    pub lef: Option<PathBuf>,
    /// Optional extracted parasitic SPICE netlist (`pex_spice`).
    #[arg(long)]
    pub pex_spice: Option<PathBuf>,
    /// Optional extracted SPEF parasitic file.
    #[arg(long)]
    pub spef: Option<PathBuf>,
    /// Optional updated electrical revision (`elec_rev`) for the schematic source.
    #[arg(long)]
    pub elec_rev: Option<String>,
    /// Optional layout revision identifier (defaults to `sha256:<gds_sha256>`).
    #[arg(long)]
    pub layout_rev: Option<String>,
    /// Record pre-verified DRC evidence bound to `layout_rev`.
    #[arg(long, value_enum)]
    pub drc_status: Option<DrcArg>,
    /// Record pre-verified LVS evidence bound to `layout_rev` and `elec_rev`.
    #[arg(long, value_enum)]
    pub lvs_status: Option<LvsArg>,
    /// Record pre-verified PEX evidence bound to `layout_rev`.
    #[arg(long, value_enum)]
    pub pex_status: Option<PexArg>,
    /// Run native `rustdrc`, `rustlvs`, and strict-port `rustrcx` checks to establish Tier 3.
    #[arg(long)]
    pub run_checks: bool,
    /// Optional explicit comma-separated external port list for strict `rustrcx` extraction
    /// (defaults to the manifest's declared interface pin names).
    #[arg(long)]
    pub expected_ports: Option<String>,
    /// Optional path to `rustdrc` binary.
    #[arg(long)]
    pub rustdrc: Option<PathBuf>,
    /// Optional path to `rustlvs` binary.
    #[arg(long)]
    pub rustlvs: Option<PathBuf>,
    /// Optional path to `rustrcx` binary.
    #[arg(long)]
    pub rustrcx: Option<PathBuf>,
    /// Optional path to `rustlayout` binary (used when exporting `.rlayout` to GDS).
    #[arg(long)]
    pub rustlayout: Option<PathBuf>,
}

fn find_tool(explicit: Option<PathBuf>, work_rel: &str, fallback: &str) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return engine::resolve_tool(&path);
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            let candidate = dir.join(work_rel);
            candidate.is_file().then_some(candidate)
        });
    engine::resolve_tool(&local.unwrap_or_else(|| PathBuf::from(fallback)))
}

fn copy_view(root: &Path, src: &Path, rel: String, limit: u64) -> Result<ArtifactRef> {
    let bytes = read_bytes(src, limit)?;
    let dst = root.join(&rel);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::canonicalize(src).ok() != fs::canonicalize(&dst).ok() {
        storage::write(&dst, &bytes, limit)?;
    }
    Ok(ArtifactRef {
        path: rel,
        sha256: storage::sha(&bytes),
    })
}

fn export_rlayout_gds(
    rlayout: &Path,
    out_gds: &Path,
    tool: Option<PathBuf>,
    work: &Path,
) -> Result<()> {
    let bin = find_tool(
        tool,
        ".work/target/RustLayout/release/rustlayout",
        "rustlayout",
    )?;
    let args = vec![
        "export-gds".into(),
        rlayout.display().to_string(),
        "--out".into(),
        out_gds.display().to_string(),
    ];
    let limits = ProcessLimits {
        timeout_secs: 120,
        memory_mib: 4096,
        max_log_bytes: 1 << 20,
    };
    let run = native_process::run(
        &bin,
        &args,
        &std::env::current_dir()?,
        &work.join("export-gds"),
        &limits,
        true,
    )?;
    if !run.success() {
        return Err(Error::new(
            "PROMOTE_EXPORT_GDS",
            format!(
                "rustlayout export-gds failed: {}",
                String::from_utf8_lossy(&read_bytes(&run.stderr, 1 << 20)?)
            ),
        ));
    }
    Ok(())
}

fn check_lef_conformance(doc: &MacroAbstractDoc, lef_path: &Path) -> Result<(bool, Value)> {
    let bounds = ResourceLimits::default();
    let text = read_text(lef_path, &bounds)?;
    let parsed = lef::parse(&text, &bounds)?;
    let cell = parsed
        .masters
        .get(&doc.master)
        .ok_or_else(|| invalid(format!("LEF does not define MACRO {}", doc.master)))?;
    let dbu = f64::from(doc.dbu_per_um);
    let actual_size = cell
        .size
        .ok_or_else(|| invalid(format!("LEF MACRO {} lacks SIZE", doc.master)))?
        .map(|v| (v * dbu).round() as i64);
    let size_changed = actual_size != doc.interface.size_dbu;

    let mut lef_pins: BTreeMap<&str, Option<[i64; 4]>> = BTreeMap::new();
    for pin in &cell.pins {
        lef_pins.insert(
            pin.name.as_str(),
            pin.bbox.map(|b| b.map(|v| (v * dbu).round() as i64)),
        );
    }
    let expected_names: BTreeSet<&str> =
        doc.interface.pins.iter().map(|p| p.name.as_str()).collect();
    let actual_names: BTreeSet<&str> = lef_pins.keys().copied().collect();
    let missing_pins: Vec<String> = expected_names
        .difference(&actual_names)
        .map(|s| (*s).to_owned())
        .collect();
    let extra_pins: Vec<String> = actual_names
        .difference(&expected_names)
        .map(|s| (*s).to_owned())
        .collect();
    let mut moved_pins = Vec::new();
    for pin in &doc.interface.pins {
        if !pin.locked || pin.rects_dbu.is_empty() {
            continue;
        }
        if let Some(Some(actual_box)) = lef_pins.get(pin.name.as_str()) {
            let expected_box = pin.rects_dbu.iter().copied().reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            if expected_box != Some(*actual_box) {
                moved_pins.push(pin.name.clone());
            }
        }
    }
    let conforming =
        !size_changed && missing_pins.is_empty() && extra_pins.is_empty() && moved_pins.is_empty();
    let detail = json!({
        "conforming": conforming,
        "expected_size_dbu": doc.interface.size_dbu,
        "actual_size_dbu": actual_size,
        "size_changed": size_changed,
        "missing_pins": missing_pins,
        "extra_pins": extra_pins,
        "moved_pins": moved_pins,
    });
    Ok((conforming, detail))
}

fn run_drc_check(
    doc: &MacroAbstractDoc,
    gds_path: &Path,
    tool: Option<PathBuf>,
    work: &Path,
) -> Result<(CheckStatus, Value)> {
    let bin = find_tool(tool, ".work/target/RustDRC/release/rustdrc", "rustdrc")?;
    let args = vec![
        "check".into(),
        "--gds".into(),
        gds_path.display().to_string(),
        "--pdk".into(),
        doc.pdk.clone(),
        "--top".into(),
        doc.master.clone(),
        "--suite".into(),
        "main".into(),
        "--json".into(),
    ];
    let limits = ProcessLimits {
        timeout_secs: 180,
        memory_mib: 4096,
        max_log_bytes: 2 << 20,
    };
    let run = native_process::run(
        &bin,
        &args,
        &std::env::current_dir()?,
        &work.join("rustdrc"),
        &limits,
        true,
    )?;
    let stdout = read_bytes(&run.stdout, 2 << 20)?;
    let parsed: Value = serde_json::from_slice(&stdout)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&stdout)}));
    let violations = parsed["total_violations"]
        .as_u64()
        .or_else(|| parsed["violations"].as_array().map(|a| a.len() as u64))
        .or_else(|| parsed["violation_count"].as_u64())
        .or_else(|| parsed["summary"]["total_violations"].as_u64())
        .unwrap_or(if run.success() { 0 } else { 1 });
    let status = if run.success() && violations == 0 {
        CheckStatus::Clean
    } else {
        CheckStatus::Failing
    };
    Ok((
        status,
        json!({"exit_code": run.exit_code, "violations": violations, "report": parsed}),
    ))
}

fn run_lvs_check(
    doc: &MacroAbstractDoc,
    gds_path: &Path,
    cdl_path: &Path,
    tool: Option<PathBuf>,
    work: &Path,
) -> Result<(CheckStatus, Value)> {
    let bin = find_tool(tool, ".work/target/RustLVS/release/rustlvs", "rustlvs")?;
    let args = vec![
        "compare".into(),
        "--layout".into(),
        gds_path.display().to_string(),
        "--schematic".into(),
        cdl_path.display().to_string(),
        "--pdk".into(),
        doc.pdk.clone(),
        "--top".into(),
        doc.master.clone(),
        "--json".into(),
    ];
    let limits = ProcessLimits {
        timeout_secs: 180,
        memory_mib: 4096,
        max_log_bytes: 2 << 20,
    };
    let run = native_process::run(
        &bin,
        &args,
        &std::env::current_dir()?,
        &work.join("rustlvs"),
        &limits,
        true,
    )?;
    let stdout = read_bytes(&run.stdout, 2 << 20)?;
    let parsed: Value = serde_json::from_slice(&stdout)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&stdout)}));
    let matched = parsed["matched"].as_bool().unwrap_or_else(|| {
        parsed["verdict"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case("pass"))
    });
    let status = if run.success() && matched {
        CheckStatus::Pass
    } else {
        CheckStatus::Failing
    };
    Ok((
        status,
        json!({"exit_code": run.exit_code, "matched": matched, "report": parsed}),
    ))
}

fn run_pex_check(
    doc: &MacroAbstractDoc,
    gds_path: &Path,
    out_spice: &Path,
    out_spef: &Path,
    expected_ports_override: Option<&str>,
    tool: Option<PathBuf>,
    work: &Path,
) -> Result<(PexStatus, Value)> {
    let bin = find_tool(tool, ".work/target/RustRCX/release/rustrcx", "rustrcx")?;
    let expected_ports = expected_ports_override
        .map(str::to_owned)
        .unwrap_or_else(|| {
            doc.interface
                .pins
                .iter()
                .map(|p| p.name.replace('[', "_").replace(']', ""))
                .collect::<Vec<_>>()
                .join(",")
        });
    let mut args = vec![
        "extract-gds".into(),
        gds_path.display().to_string(),
        "--pdk".into(),
        doc.pdk.clone(),
        "--cell".into(),
        doc.master.clone(),
        "--strict-ports".into(),
        "--out-spice".into(),
        out_spice.display().to_string(),
        "--out-spef".into(),
        out_spef.display().to_string(),
        "--json".into(),
    ];
    if !expected_ports.is_empty() {
        args.extend(["--expected-ports".into(), expected_ports]);
    }
    let limits = ProcessLimits {
        timeout_secs: 180,
        memory_mib: 4096,
        max_log_bytes: 2 << 20,
    };
    let run = native_process::run(
        &bin,
        &args,
        &std::env::current_dir()?,
        &work.join("rustrcx"),
        &limits,
        true,
    )?;
    let stdout = read_bytes(&run.stdout, 2 << 20)?;
    let parsed: Value = serde_json::from_slice(&stdout)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&stdout)}));
    let status = if run.success() && out_spice.is_file() {
        PexStatus::Verified
    } else {
        PexStatus::Failing
    };
    Ok((
        status,
        json!({"exit_code": run.exit_code, "report": parsed}),
    ))
}

pub(super) fn run(args: Promote) -> Result<Value> {
    let mut doc = load(&args.manifest)?;
    let prev_tier = doc.derived_tier();
    let prev_revs = doc.revs.clone();
    let root = fs::canonicalize(&args.manifest)?
        .parent()
        .ok_or_else(|| invalid("missing manifest parent directory"))?
        .to_owned();
    fs::create_dir_all(root.join("views"))?;
    let work = root.join(format!(".promote-{}", std::process::id()));
    fs::create_dir_all(&work)?;

    let outcome = (|| -> Result<Value> {
        let gds_source = match (&args.gds, &args.layout) {
            (Some(gds), _) => Some(gds.clone()),
            (None, Some(layout)) => {
                if layout
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("rlayout"))
                {
                    let exported = work.join(format!("{}.gds", doc.master));
                    export_rlayout_gds(layout, &exported, args.rustlayout.clone(), &work)?;
                    Some(exported)
                } else {
                    Some(layout.clone())
                }
            }
            (None, None) => None,
        };

        if let Some(src) = &gds_source {
            let rel = format!("views/{}.gds", doc.master);
            doc.views.gds_real = Some(copy_view(&root, src, rel, MAX_GDS_BYTES)?);
        } else if doc.views.gds_real.is_none() {
            return Err(invalid(
                "promote requires --gds or --layout (or an existing gds_real view)",
            ));
        }

        if let Some(cdl) = &args.cdl {
            let rel = format!("views/{}.cdl", doc.master);
            doc.views.cdl = Some(copy_view(&root, cdl, rel, MAX_BYTES)?);
        }
        if let Some(pex) = &args.pex_spice {
            let rel = format!("views/{}_pex.spice", doc.master);
            doc.views.pex_spice = Some(copy_view(&root, pex, rel, MAX_BYTES)?);
        }
        if let Some(spef) = &args.spef {
            let rel = format!("views/{}.spef", doc.master);
            doc.views.spef = Some(copy_view(&root, spef, rel, MAX_BYTES)?);
        }

        if let Some(layout) = &args.layout {
            doc.source.layout = layout
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned);
        } else if doc.source.layout.is_none() {
            doc.source.layout = doc.views.gds_real.as_ref().map(|v| v.path.clone());
        }
        if let Some(elec_rev) = &args.elec_rev {
            if elec_rev.is_empty() {
                return Err(invalid("--elec-rev cannot be empty"));
            }
            doc.source.elec_rev = elec_rev.clone();
        }
        let gds_ref = doc
            .views
            .gds_real
            .as_ref()
            .ok_or_else(|| invalid("missing gds_real view"))?;
        let layout_rev = args
            .layout_rev
            .clone()
            .unwrap_or_else(|| format!("sha256:{}", gds_ref.sha256));
        if layout_rev.is_empty() {
            return Err(invalid("--layout-rev cannot be empty"));
        }
        doc.source.layout_rev = Some(layout_rev.clone());

        let mut contract_report = Value::Null;
        if let Some(lef_path) = &args.lef {
            let (conforming, detail) = check_lef_conformance(&doc, lef_path)?;
            contract_report = detail;
            doc.evidence.contract = ContractEvidence {
                status: if conforming {
                    ContractStatus::Conforming
                } else {
                    ContractStatus::Deviation
                },
                interface_rev: Some(doc.compute_interface_rev()),
            };
        } else if doc.evidence.contract.status != ContractStatus::Deviation {
            doc.evidence.contract = ContractEvidence {
                status: ContractStatus::Conforming,
                interface_rev: Some(doc.compute_interface_rev()),
            };
        }

        let mut checks_report = json!({});
        if args.run_checks {
            let gds_abs = root.join(&gds_ref.path);
            let (drc_status, drc_json) =
                run_drc_check(&doc, &gds_abs, args.rustdrc.clone(), &work)?;
            doc.evidence.drc = CheckEvidence {
                status: drc_status,
                layout_rev: Some(layout_rev.clone()),
                elec_rev: None,
            };
            checks_report["drc"] = drc_json;

            if let Some(cdl_ref) = &doc.views.cdl {
                let cdl_abs = root.join(&cdl_ref.path);
                let (lvs_status, lvs_json) =
                    run_lvs_check(&doc, &gds_abs, &cdl_abs, args.rustlvs.clone(), &work)?;
                doc.evidence.lvs = CheckEvidence {
                    status: lvs_status,
                    layout_rev: Some(layout_rev.clone()),
                    elec_rev: Some(doc.source.elec_rev.clone()),
                };
                checks_report["lvs"] = lvs_json;
            } else {
                doc.evidence.lvs = CheckEvidence {
                    status: CheckStatus::Unverified,
                    layout_rev: None,
                    elec_rev: None,
                };
                checks_report["lvs"] = json!({"skipped": "missing cdl view"});
            }

            let out_spice = root.join(format!("views/{}_pex.spice", doc.master));
            let out_spef = root.join(format!("views/{}.spef", doc.master));
            let (pex_status, pex_json) = run_pex_check(
                &doc,
                &gds_abs,
                &out_spice,
                &out_spef,
                args.expected_ports.as_deref(),
                args.rustrcx.clone(),
                &work,
            )?;
            if pex_status == PexStatus::Verified {
                doc.views.pex_spice = Some(copy_view(
                    &root,
                    &out_spice,
                    format!("views/{}_pex.spice", doc.master),
                    MAX_BYTES,
                )?);
                if out_spef.is_file() {
                    doc.views.spef = Some(copy_view(
                        &root,
                        &out_spef,
                        format!("views/{}.spef", doc.master),
                        MAX_BYTES,
                    )?);
                }
            }
            doc.evidence.pex = PexEvidence {
                status: pex_status,
                layout_rev: Some(layout_rev.clone()),
            };
            checks_report["pex"] = pex_json;
        } else {
            if let Some(drc) = args.drc_status {
                let st = match drc {
                    DrcArg::Clean => CheckStatus::Clean,
                    DrcArg::Failing => CheckStatus::Failing,
                    DrcArg::Unverified => CheckStatus::Unverified,
                };
                doc.evidence.drc = CheckEvidence {
                    status: st,
                    layout_rev: (st != CheckStatus::Unverified).then(|| layout_rev.clone()),
                    elec_rev: None,
                };
            }
            if let Some(lvs) = args.lvs_status {
                let st = match lvs {
                    LvsArg::Pass => CheckStatus::Pass,
                    LvsArg::Failing => CheckStatus::Failing,
                    LvsArg::Unverified => CheckStatus::Unverified,
                };
                doc.evidence.lvs = CheckEvidence {
                    status: st,
                    layout_rev: (st != CheckStatus::Unverified).then(|| layout_rev.clone()),
                    elec_rev: (st != CheckStatus::Unverified).then(|| doc.source.elec_rev.clone()),
                };
            }
            if let Some(pex) = args.pex_status {
                let st = match pex {
                    PexArg::Verified => PexStatus::Verified,
                    PexArg::Failing => PexStatus::Failing,
                    PexArg::Unverified => PexStatus::Unverified,
                    PexArg::Absent => PexStatus::Absent,
                };
                doc.evidence.pex = PexEvidence {
                    status: st,
                    layout_rev: matches!(st, PexStatus::Verified | PexStatus::Failing)
                        .then(|| layout_rev.clone()),
                };
            }
        }

        doc.refresh_revs();
        storage::json(&args.manifest, &doc, MAX_BYTES)?;
        let new_tier = doc.derived_tier();

        let area_um2 = (doc.interface.size_dbu[0] as f64 * doc.interface.size_dbu[1] as f64)
            / f64::from(doc.dbu_per_um).powi(2);
        let calibration = doc.interface.estimator.as_ref().map(|est| {
            let actual_area_um2 = contract_report["actual_size_dbu"]
                .as_array()
                .and_then(|arr| Some((arr.first()?.as_i64()?, arr.get(1)?.as_i64()?)))
                .map_or(area_um2, |(w, h)| {
                    (w as f64 * h as f64) / f64::from(doc.dbu_per_um).powi(2)
                });
            let calibrated_k_route = if area_um2 > 0.0 {
                est.k_route * (actual_area_um2 / area_um2)
            } else {
                est.k_route
            };
            json!({
                "estimator": est.kind,
                "estimated_area_um2": area_um2,
                "actual_area_um2": actual_area_um2,
                "original_k_route": est.k_route,
                "calibrated_k_route": calibrated_k_route,
            })
        });

        let mut report = status(&args.manifest)?;
        report["promotion"] = json!({
            "prev_tier": prev_tier,
            "new_tier": new_tier,
            "interface_unchanged": doc.revs.interface_rev == prev_revs.interface_rev,
            "body_changed": doc.revs.body_rev != prev_revs.body_rev,
            "contract": contract_report,
            "checks": checks_report,
            "calibration": calibration,
            "extracted_view_ready": new_tier == rusteda_ams_contract::AbstractTier::Tier3Signoff
                && doc.views.pex_spice.is_some(),
        });
        Ok(report)
    })();

    let _ = fs::remove_dir_all(&work);
    outcome
}
