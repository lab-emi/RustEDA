// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Virtual analog macro estimation and files-only pin negotiation.
#![deny(unsafe_code)]
mod estimate;
mod promote;
mod views;

use super::{native_process, storage};
use crate::{
    cli::{OutputFormat, PdkArg},
    design::{self, read_bytes},
    engine,
    error::{Error, Result},
    process::ProcessLimits,
};
use clap::{Parser, Subcommand, ValueEnum};
use rusteda_ams_contract::{AbstractTier, ArtifactRef, MacroAbstractDoc};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const MAX_BYTES: u64 = 16 << 20;
const UNTIMED: &str = "unconstrained (analog boundary)";
fn invalid(message: impl Into<String>) -> Error {
    Error::new("MACRO_ABSTRACT", message)
}

#[derive(Parser)]
#[command(
    name = "rusteda abstract",
    about = "Estimate, negotiate and inspect analog macro abstracts"
)]
struct Cli {
    #[arg(long,global=true,value_enum,default_value_t=OutputFormat::Json)]
    format: OutputFormat,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Write a Tier 0 planning interface without layout or timing claims.
    Estimate(Estimate),
    /// Lock track-aligned pin slots using the placed design.
    Negotiate {
        #[arg(long = "abstract")]
        manifest: PathBuf,
        #[arg(long)]
        def: PathBuf,
        #[arg(long = "lef", required = true)]
        lefs: Vec<PathBuf>,
        #[arg(long)]
        rustroad: Option<PathBuf>,
    },
    /// Promote a virtual/draft macro abstract with real layout and verification evidence.
    Promote(Box<promote::Promote>),
    /// Recompute tier, receipt blockers and view digests.
    Status { manifest: PathBuf },
}
#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "snake_case")]
enum Estimator {
    Explicit,
    DensityTable,
    PcellBbox,
}
#[derive(clap::Args)]
struct Estimate {
    #[arg(long)]
    master: String,
    #[arg(long, value_enum)]
    pdk: PdkArg,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, conflicts_with = "spec")]
    schem: Option<PathBuf>,
    /// JSON ports with name, direction, use, bus_width and cap_ff, plus optional devices.
    #[arg(long)]
    spec: Option<PathBuf>,
    #[arg(long, value_enum)]
    estimator: Option<Estimator>,
    /// Requested width x height in microns, rounded up to whole sites.
    #[arg(long)]
    size_um: Option<String>,
    #[arg(long, default_value_t = 2.4)]
    k_route: f64,
    #[arg(long, default_value_t = 5.0)]
    halo_um: f64,
}

pub fn run_abstract_value(args: Vec<std::ffi::OsString>) -> Result<Value> {
    let cli = Cli::parse_from(args);
    match cli.action {
        Action::Estimate(args) => estimate::run(args),
        Action::Promote(args) => promote::run(*args),
        Action::Status { manifest } => status(&manifest),
        Action::Negotiate {
            manifest,
            def,
            lefs,
            rustroad,
        } => negotiate(&manifest, &def, &lefs, rustroad),
    }
}

pub fn run_abstract(args: Vec<std::ffi::OsString>) -> ExitCode {
    let cli = Cli::parse_from(args);
    let format = cli.format;
    let result = match cli.action {
        Action::Estimate(args) => estimate::run(args),
        Action::Promote(args) => promote::run(*args),
        Action::Status { manifest } => status(&manifest),
        Action::Negotiate {
            manifest,
            def,
            lefs,
            rustroad,
        } => negotiate(&manifest, &def, &lefs, rustroad),
    };
    let report = result.unwrap_or_else(
        |e| json!({"schema":"rusteda.v1","ok":false,"error":{"code":e.code,"message":e.message}}),
    );
    let mut out = std::io::stdout().lock();
    let written = if matches!(format, OutputFormat::Text) && report["tier"].is_string() {
        writeln!(
            out,
            "{}  {}  signoff eligible = {}\n{}\n{}",
            report["master"].as_str().unwrap_or_default(),
            report["tier"].as_str().unwrap_or_default(),
            report["signoff_eligible"],
            report["blocking_reasons"],
            report["untimed_pins"]
        )
    } else {
        writeln!(out, "{report}")
    };
    if report["ok"] == true && written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

fn load(path: &Path) -> Result<MacroAbstractDoc> {
    let doc: MacroAbstractDoc = serde_json::from_slice(&read_bytes(path, MAX_BYTES)?)?;
    if !design::identifier(&doc.master) || doc.dbu_per_um == 0 {
        return Err(invalid("invalid abstract identity"));
    }
    Ok(doc)
}

fn digest(root: &Path, view: &ArtifactRef) -> Result<bool> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut file =
        fs::File::open(design::resolve(root, Path::new(&view.path))?)?.take((4 << 30) + 1);
    if std::io::copy(&mut file, &mut hash)? > 4 << 30 {
        return Err(invalid("view exceeds 4 GiB"));
    }
    Ok(format!("{:x}", hash.finalize())
        .eq_ignore_ascii_case(view.sha256.trim_start_matches("sha256:")))
}

fn status(path: &Path) -> Result<Value> {
    let doc = load(path)?;
    let root = path.parent().unwrap_or(Path::new("."));
    let v = &doc.views;
    let mut errors = Vec::new();
    if doc.revs.interface_rev != doc.compute_interface_rev() {
        errors.push("stale interface_rev".into())
    }
    if doc.revs.body_rev != doc.compute_body_rev() {
        errors.push("stale body_rev".into())
    }
    let mut verified = Vec::new();
    for view in v
        .lef
        .iter()
        .chain(v.lib.values())
        .chain(&v.verilog)
        .chain(&v.gds_preview)
        .chain(&v.gds_real)
        .chain(&v.cdl)
        .chain(&v.pex_spice)
        .chain(&v.spef)
    {
        match digest(root, view) {
            Ok(true) => verified.push(&view.path),
            Ok(false) => errors.push(format!("SHA-256 mismatch: {}", view.path)),
            Err(e) => errors.push(e.to_string()),
        }
    }
    if let Some(sdc) = &doc.timing.sdc {
        // The v1 schema binds the SDC path in timing, without an ArtifactRef.
        // Generated stubs are reproducible, so compare their actual contents.
        match read_bytes(&root.join(sdc), MAX_BYTES) {
            Ok(bytes) if doc.timing.model == "stub" && bytes != views::sdc(&doc).as_bytes() => {
                errors.push("SDC stub mismatch".into())
            }
            Err(e) => errors.push(e.to_string()),
            _ => {}
        }
    }
    let tier = doc.derived_tier();
    let mut blockers = doc.signoff_blockers();
    blockers.extend(errors.iter().cloned());
    if tier < AbstractTier::Tier3Signoff {
        blockers.insert(0, "RSCHEM_VIRTUAL_MACRO_UNRESOLVED".into())
    }
    let untimed: std::collections::BTreeMap<_, _> = doc
        .interface
        .pins
        .iter()
        .filter(|p| p.pin_use == "ANALOG" && doc.timing.model == "stub")
        .map(|p| (&p.name, UNTIMED))
        .collect();
    Ok(
        json!({"schema":"rusteda.v1","ok":errors.is_empty(),"master":doc.master,"tier":tier,
        "revs":doc.revs,"signoff_eligible":blockers.is_empty(),"blocking_reasons":blockers,"verified_views":verified,
        "integrity_errors":errors,"untimed_pins":untimed,"size_dbu":doc.interface.size_dbu,"pdk":doc.pdk}),
    )
}

fn negotiate(path: &Path, def: &Path, lefs: &[PathBuf], tool: Option<PathBuf>) -> Result<Value> {
    let original = load(path)?;
    if original.views.gds_real.is_some() || status(path)?["ok"] != true {
        return Err(invalid("negotiation requires intact virtual views"));
    }
    let root = fs::canonicalize(path)?
        .parent()
        .ok_or_else(|| invalid("missing parent"))?
        .to_owned();
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            let p = dir.join(".work/target/RustROAD/release/rustroad");
            p.is_file().then_some(p)
        });
    let tool = engine::resolve_tool(&tool.or(local).unwrap_or_else(|| PathBuf::from("rustroad")))?;
    let work = root.join(format!(".pin-plan-{}", std::process::id()));
    fs::create_dir(&work)?;
    let result = (|| {
        let out = work.join("abstract.json");
        let mut args = vec![
            "pin-plan".into(),
            "--format".into(),
            "json".into(),
            "--macro".into(),
            original.master.clone(),
            "--abstract".into(),
            path.display().to_string(),
            "--def".into(),
            def.display().to_string(),
            "--out-abstract".into(),
            out.display().to_string(),
        ];
        for lef in lefs {
            args.extend(["--lef".into(), lef.display().to_string()])
        }
        let limits = ProcessLimits {
            timeout_secs: 120,
            memory_mib: 4096,
            max_log_bytes: 1 << 20,
        };
        let run = native_process::run(
            &tool,
            &args,
            &std::env::current_dir()?,
            &work.join("log"),
            &limits,
            true,
        )?;
        if !run.success() {
            return Err(Error::new(
                "PIN_PLAN",
                format!(
                    "rustroad pin-plan failed: {}",
                    String::from_utf8_lossy(&read_bytes(&run.stderr, 1 << 20)?)
                ),
            ));
        }
        let report: Value = serde_json::from_slice(&read_bytes(&run.stdout, 1 << 20)?)?;
        let mut doc = load(&out)?;
        // Accept changes to unlocked slots only. In particular a planner
        // cannot change the layer, pin identity, timing, evidence or sources.
        let mut expected = original.clone();
        for (before, after) in expected.interface.pins.iter_mut().zip(&doc.interface.pins) {
            if !before.locked {
                before.edge.clone_from(&after.edge);
                before.rects_dbu.clone_from(&after.rects_dbu);
                before.locked = true;
            }
        }
        expected
            .evidence
            .contract
            .clone_from(&doc.evidence.contract);
        expected.refresh_revs();
        if report["schema"] != "rustroad.pin-plan.v1"
            || report["ok"] != true
            || doc.derived_tier() != AbstractTier::Tier1Contract
            || doc != expected
            || report["master"] != doc.master
            || report["interface_rev"] != doc.revs.interface_rev
            || load(path)? != original
        {
            return Err(invalid("stale or inconsistent pin-plan result"));
        }
        views::physical(&root, &mut doc)?;
        storage::json(path, &doc, MAX_BYTES)?;
        let mut value = status(path)?;
        value["pin_plan"] = report;
        Ok(value)
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(root: &Path) -> Estimate {
        Estimate {
            master: "amp".into(),
            pdk: PdkArg::Sky130A,
            out_dir: root.join("amp"),
            schem: None,
            spec: None,
            estimator: Some(Estimator::DensityTable),
            size_um: None,
            k_route: 2.4,
            halo_um: 5.0,
        }
    }

    #[test]
    fn v1_density_estimate_preserves_rails_and_is_reproducible() {
        let temp = tempfile::tempdir().unwrap();
        let sheet = temp.path().join("amp.rschem");
        let out = temp.path().join("amp");
        let manifest = out.join("abstract.json");
        fs::write(
            &sheet,
            json!({
                "schema":"rustschem.sheet.v1","name":"amp","pdk":"sky130A",
                "ports":[{"name":"vin","direction":"passive","bus_width":2,"pos":[0,0]}],
                "labels":[{"name":"AVDD","kind":"supply","pos":[0,1]},
                          {"name":"AVSS","kind":"ground","pos":[0,2]}],
                "instances":[{"symbol":"resistor","refdes":"R1","count":20}]
            })
            .to_string(),
        )
        .unwrap();
        let estimate = || {
            estimate::run(Estimate {
                schem: Some(sheet.clone()),
                ..request(temp.path())
            })
            .unwrap()
        };
        let report = estimate();
        assert_eq!(report["tier"], "Tier0Virtual");
        assert_eq!(report["untimed_pins"]["vin[1]"], UNTIMED);
        assert_eq!(
            report["blocking_reasons"][0],
            "RSCHEM_VIRTUAL_MACRO_UNRESOLVED"
        );
        let doc = load(&manifest).unwrap();
        assert_eq!(doc.interface.pins.len(), 4);
        assert_eq!(doc.interface.pins[2].name, "AVDD");
        assert_eq!(doc.interface.pins[3].pin_use, "GROUND");
        assert_eq!(doc.interface.size_dbu, [27140, 27200]);
        assert_eq!(
            doc.interface.estimator.as_ref().unwrap().kind,
            "density_table"
        );
        assert_eq!(doc.evidence, Default::default());
        assert!(doc.source.elec_rev.starts_with("sha256:"));
        assert_eq!(report, estimate());
        assert_eq!(doc, load(&manifest).unwrap());
        fs::write(out.join("views/amp.sdc"), "stale").unwrap();
        assert_eq!(status(&manifest).unwrap()["ok"], false);
        fs::write(out.join("views/amp.lef"), "changed").unwrap();
        assert!(
            status(&manifest).unwrap()["integrity_errors"]
                .to_string()
                .contains("SHA-256")
        );
    }

    #[test]
    fn explicit_spec_checks_revision_capacitance_timing_and_invalid_dimensions() {
        let temp = tempfile::tempdir().unwrap();
        let spec = temp.path().join("spec.json");
        fs::write(
            &spec,
            json!({
                "elec_rev":"r4", "size_um":[32,32],
                "pins":[{"name":"vout","direction":"output","use":"ANALOG","cap_ff":12.5},
                {"name":"en","direction":"input","use":"SIGNAL"}]
            })
            .to_string(),
        )
        .unwrap();
        let make = || Estimate {
            spec: Some(spec.clone()),
            estimator: Some(Estimator::Explicit),
            ..request(temp.path())
        };
        let report = estimate::run(make()).unwrap();
        assert_eq!(report["ok"], true);
        let doc = load(&temp.path().join("amp/abstract.json")).unwrap();
        assert_eq!(doc.source.elec_rev, "r4");
        assert_eq!(doc.timing.pins["vout"].cap_ff, 12.5);
        assert_eq!(doc.interface.pins[1].net_class, "digital_signal");
        assert_eq!(doc.interface.size_dbu, [32200, 32640]);
        let lib = fs::read_to_string(temp.path().join("amp/views/amp_tt.lib")).unwrap();
        assert!(lib.contains("capacitance : 0.0125;"));
        assert!(!lib.contains("timing ("));
        assert!(
            estimate::run(Estimate {
                size_um: Some("NaNx2".into()),
                ..make()
            })
            .is_err()
        );
        assert!(
            estimate::run(Estimate {
                size_um: Some("1x1".into()),
                ..make()
            })
            .is_err()
        );
        assert_eq!(doc, load(&temp.path().join("amp/abstract.json")).unwrap());
    }

    #[test]
    fn pcell_bbox_estimator_computes_deterministic_3pdk_outlines() {
        let temp = tempfile::tempdir().unwrap();
        let spec = temp.path().join("cmp.json");
        fs::write(
            &spec,
            json!({
                "elec_rev": "sha256:cmp_v1",
                "pins": [
                    {"name": "vinp", "direction": "input", "use": "ANALOG"},
                    {"name": "vinn", "direction": "input", "use": "ANALOG"},
                    {"name": "vout", "direction": "output", "use": "SIGNAL"}
                ],
                "devices": [
                    {"symbol": "ihp:sg13_lv_nmos", "params": {"w": "10u", "l": "0.25u", "ng": "4", "m": "2"}},
                    {"symbol": "ihp:sg13_lv_pmos", "params": {"w": "20u", "l": "0.25u", "ng": "4", "m": "2"}},
                    {"symbol": "ihp:rhigh", "params": {"r": "36k"}},
                    {"symbol": "ihp:cap_cmim", "params": {"c": "256f"}}
                ]
            })
            .to_string(),
        )
        .unwrap();
        for (pdk, tag) in [
            (PdkArg::IhpSg13g2, "ihp"),
            (PdkArg::Sky130A, "sky"),
            (PdkArg::Gf180mcuD, "gf"),
        ] {
            let out = temp.path().join(tag);
            let report = estimate::run(Estimate {
                master: "sar_cmp".into(),
                pdk,
                out_dir: out.clone(),
                schem: None,
                spec: Some(spec.clone()),
                estimator: Some(Estimator::PcellBbox),
                size_um: None,
                k_route: 2.2,
                halo_um: 5.0,
            })
            .unwrap();
            assert_eq!(report["ok"], true, "{tag}: {report}");
            let doc = load(&out.join("abstract.json")).unwrap();
            let est = doc.interface.estimator.as_ref().unwrap();
            assert_eq!(est.kind, "pcell_bbox");
            assert_eq!(est.confidence_pct, 75);
            assert!(doc.interface.size_dbu[0] > 0 && doc.interface.size_dbu[1] > 0);
        }
    }

    #[test]
    fn v2_rschem_packed_bus_ports_and_testbench_only_filtering() {
        let temp = tempfile::tempdir().unwrap();
        let rschem = temp.path().join("sar_analog.rschem");
        fs::write(
            &rschem,
            json!({
                "schema": "rustschem.sheet.v2",
                "elec_rev": "sha256:sar_v2",
                "ports": [
                    {"name": "dac_code", "direction": "input", "discipline": "logic", "shape": {"packed": {"left": 3, "right": 0}}},
                    {"name": "vin", "direction": "input", "discipline": "electrical", "shape": "scalar"},
                    {"name": "cmp_out", "direction": "output", "discipline": "logic", "shape": "scalar"}
                ],
                "instances": [
                    {"symbol": "ihp:sg13_lv_nmos", "params": {"w": "4u", "l": "0.25u"}},
                    {"symbol": "analog_basic:vdc", "testbench_only": true, "area_um2": 100000.0}
                ]
            })
            .to_string(),
        )
        .unwrap();
        let out = temp.path().join("out");
        let report = estimate::run(Estimate {
            master: "sar_analog".into(),
            pdk: PdkArg::IhpSg13g2,
            out_dir: out.clone(),
            schem: Some(rschem),
            spec: None,
            estimator: Some(Estimator::PcellBbox),
            size_um: None,
            k_route: 2.2,
            halo_um: 5.0,
        })
        .unwrap();
        assert_eq!(report["ok"], true, "{report}");
        let doc = load(&out.join("abstract.json")).unwrap();
        let names: Vec<&str> = doc.interface.pins.iter().map(|p| p.name.as_str()).collect();
        for bit in [
            "dac_code[3]",
            "dac_code[2]",
            "dac_code[1]",
            "dac_code[0]",
            "vin",
            "cmp_out",
        ] {
            assert!(names.contains(&bit), "missing {bit} in {names:?}");
        }
        // Testbench-only 100,000 um^2 source must NOT blow up the macro outline.
        assert!(
            doc.interface.size_dbu[0] < 100_000,
            "unexpected bloat: {:?}",
            doc.interface.size_dbu
        );
    }
}
