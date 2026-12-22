// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{CORNERS, Graph, SramInputs, args};
use crate::design_flow::signoff::OVERLAYS;
use crate::{
    checks,
    design::{self, VerifyMode},
    error::Result,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub(super) fn verification(
    g: &mut Graph,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
    gds: &[PathBuf],
) -> Result<()> {
    let physical = g.physical_stage();
    let route = g.path(physical, "workspace");
    let prepared = |g: &Graph, name| g.path("prepare_inputs", name);
    let pdk = g.design.pdk;
    let lef_stage = if g.design.infer_sram {
        "compile_srams"
    } else {
        "prepare_inputs"
    };
    for (name, action) in [
        ("check_disconnected_pins", "check-disconnected-pins"),
        ("report_wirelength", "report-wirelength"),
        ("report_cell_frequency", "report-cell-frequency"),
    ] {
        g.add(
            name,
            action,
            &[lef_stage, physical],
            [],
            &["report.json"],
            vec![],
        )?;
    }
    let step = "extract";
    let spef = g.path(step, "design.nom.spef");
    let extract = g
        .road(
            Some(&route),
            args![
                "extract",
                "--rc-profile",
                g.path(g.rc_stage(), "rc-nom.json").display(),
                "--corner",
                "nom",
                "--out",
                spef.display(),
                "--extract-memory-mib",
                g.limits.resources.memory_mib.min(4096),
                "--max-spef-mib",
                "512",
                "--max-rc-nodes",
                "4000000",
                "--max-rc-elements",
                "24000000",
                "--max-coupling-caps",
                "16000000",
                "--max-extract-candidates",
                "65536",
                "--min-coupling-ff",
                "0.1",
                "--max-extract-work",
                (g.limits.resources.max_route_expansions as u64 * 50).max(200_000_000)
            ],
        )?
        .capture(g.path(step, "extraction.json"));
    g.add(
        step,
        "extract-nominal-spef",
        &[g.rc_stage(), physical],
        [],
        &["design.nom.spef", "extraction.json"],
        vec![extract],
    )?;
    timing(g, &spef, libraries)?;

    let step = "ir_drop";
    let power_table = g.path(step, "power-tt.json");
    let mut commands = Vec::new();
    for (rail, file) in [("VDD", "power.json"), ("VSS", "ground.json")] {
        let mut args = args![
            "ir-drop",
            "--net",
            rail,
            "--tech",
            prepared(g, "ir-tech.json").display(),
            "--power-json",
            power_table.display(),
            "--vdd",
            g.profile.voltage,
            "--json"
        ];
        if let Some(max) = g.limits.max_ir_drop_percent {
            args.extend(args!["--ir-drop-limit-pct", max]);
        }
        commands.push(
            g.road(Some(&route), args)?
                .capture(g.path(step, file))
                .findings(),
        );
    }
    g.add(
        step,
        "solve-supply-and-return-grids",
        &["prepare_inputs", physical, "power"],
        [],
        &["power-tt.json", "power.json", "ground.json"],
        commands,
    )?;
    g.add(
        "check_power_grid",
        "check-power-grid",
        &["ir_drop"],
        [],
        &["report.json"],
        vec![],
    )?;
    if let (Some(pdn_cfg), Some(pdn_spec)) = (&g.design.pdn, &g.pdn_spec) {
        let step = "pdn";
        let tech = g.tech_lef();
        let mut args = args![
            "pdn",
            "--spec",
            pdn_spec.display(),
            "--tech-lef",
            tech.display(),
            "--cell-lef",
            g.assets.cell_lef.display(),
        ];
        for macro_lef in &g.lefs[1..] {
            args.extend(args!["--macro-lef", macro_lef.display()]);
        }
        args.extend(args![
            "--floorplan",
            g.path(g.floorplan_stage(), "floorplan.json").display(),
            "--def",
            g.path(physical, "routed.def").display(),
        ]);
        let mut deps = vec![g.floorplan_stage(), physical];
        if pdn_cfg.validate_ir {
            args.extend(args![
                "--power-report",
                g.path("power", "report.json").display(),
            ]);
            deps.push("power");
        }
        args.extend(args![
            "--out-pdn",
            g.path(step, "pdn.json").display(),
            "--out-def",
            g.path(step, "pdn.def").display(),
            "--out-report",
            g.path(step, "report.json").display(),
        ]);
        let command = g
            .road(None, args)?
            .with_srams(g.design.infer_sram, SramInputs::MacroLef)
            .findings();
        let external: Vec<_> = [pdn_spec.clone(), g.assets.tech_lef.clone()]
            .into_iter()
            .chain(g.lefs.iter().cloned())
            .collect();
        g.add(
            step,
            "generate-and-validate-pdn",
            &deps,
            external,
            &["pdn.json", "pdn.def", "report.json"],
            vec![command],
        )?;
    }

    let step = "drc";
    let command = g
        .road(Some(&route), args!["verify-workspace"])?
        .capture(g.path(step, "report.json"));
    g.add(
        step,
        "verify-native-route-rules",
        &[physical],
        [],
        &["report.json"],
        vec![command],
    )?;
    let step = "check_density";
    let maximum = g.limits.max_density_percent.unwrap_or(85.0);
    let command = g
        .road(
            None,
            args![
                "check-density",
                "--mode",
                "utilization",
                "--def",
                g.path(physical, "routed.def").display(),
                "--lef",
                g.cell_lef().display(),
                "--floorplan",
                g.path(g.floorplan_stage(), "density-floorplan.json")
                    .display(),
                "--max-percent",
                maximum,
                "--json"
            ],
        )?
        .capture(g.path(step, "report.json"))
        .findings();
    g.add(
        step,
        "check-core-utilization",
        &[lef_stage, g.floorplan_stage(), physical],
        [],
        &["report.json"],
        vec![command],
    )?;
    let step = "export_gds";
    let gds_path = g.path(step, g.gds_name());
    let mut cells = if g.design.infer_sram {
        g.path("compile_srams", "cells.gds")
    } else {
        gds[0].clone()
    };
    if !g.design.macros.is_empty() {
        let bundle = "gds_bundle";
        let output = g.path(bundle, "cells.gds");
        let mut args = args![
            "bundle-cell-gds",
            "--out",
            output.display(),
            "--gds",
            cells.display()
        ];
        for path in &gds[1..] {
            args.extend(args!["--gds", path.display()]);
        }
        let inferred = g.design.infer_sram;
        g.add(
            bundle,
            "bundle-cell-gds",
            if inferred { &["compile_srams"] } else { &[] },
            gds.iter().skip(usize::from(inferred)).cloned(),
            &["cells.gds"],
            vec![g.road(None, args)?],
        )?;
        cells = output;
    }
    let commands = vec![
        g.road(
            Some(&route),
            args![
                "export-gds",
                "--cell-gds",
                cells.display(),
                "--layer-map",
                prepared(g, "layer-map.json").display(),
                "--out",
                gds_path.display(),
                "--max-gds-bytes",
                g.limits.resources.max_file_bytes
            ],
        )?
        .capture(g.path(step, "export.json")),
        g.command(
            "rustlayout",
            args![
                "info",
                gds_path.display(),
                "--top",
                g.design.top(),
                "--strict-limits",
                "--json"
            ],
        )?
        .capture(g.path(step, "layout.json")),
    ];
    let mut deps = vec!["prepare_inputs", physical];
    if !g.design.macros.is_empty() {
        deps.push("gds_bundle");
    } else if g.design.infer_sram {
        deps.push("compile_srams");
    }
    g.add(
        step,
        "stream-gds-and-inspect-layout",
        &deps,
        gds.iter().cloned(),
        &[g.gds_name(), "export.json", "layout.json"],
        commands,
    )?;
    signoff(g, &gds_path, physical)?;

    let step = "check_latchup";
    let bounds = &g.limits.resources;
    let max_input_bytes = bounds.max_file_bytes.min(256 << 20);
    let max_memory_bytes = bounds.memory_mib << 20;
    let command = g
        .command(
            "rustdrc",
            args![
                "check",
                "--gds",
                gds_path.display(),
                "--pdk",
                pdk.name(),
                "--top",
                g.design.top(),
                "--suite",
                "latchup",
                "--threads",
                g.threads.min(64),
                "--max-input-bytes",
                max_input_bytes,
                "--max-memory-bytes",
                max_memory_bytes,
                "--json"
            ],
        )?
        .capture(g.path(step, "report.json"))
        .findings();
    g.add(
        step,
        "check-contacted-well-and-substrate",
        &["export_gds"],
        [],
        &["report.json"],
        vec![command],
    )?;
    if g.design.layout_render {
        let step = "layout_render";
        let mut command = g
            .command(
                "rustlayout",
                args![
                    "render",
                    gds_path.display(),
                    "--out",
                    g.path(step, "layout.png").display(),
                    "--top",
                    g.design.top(),
                    "--preset",
                    pdk.layout_preset(),
                    "--width",
                    "1920",
                    "--json"
                ],
            )?
            .capture(g.path(step, "report.json"));
        command.optional_overlays = OVERLAYS
            .map(|(producer, name)| g.path(producer, name))
            .into();
        let deps: Vec<_> = ["export_gds"]
            .into_iter()
            .chain(OVERLAYS.map(|(producer, _)| producer))
            .collect();
        g.add(
            step,
            "render-layout",
            &deps,
            [],
            &["layout.png", "report.json"],
            vec![command],
        )?;
    }

    let mut evidence = checks::REQUIRED_REPORTS.to_vec();
    evidence.extend(
        checks::LOGIC_REPORTS
            .iter()
            .copied()
            .filter(|id| g.steps.iter().any(|step| step.id == *id)),
    );
    if g.design.infer_sram {
        evidence.push("compile_srams");
    }
    if g.design.pdn_enabled() {
        evidence.push("pdn");
    }
    if g.verify == VerifyMode::Referee {
        let step = "referee";
        let command = g
            .command(
                "referee",
                args![
                    "--pdk-root",
                    g.assets.root.display(),
                    "--pdk",
                    pdk.name(),
                    "--top",
                    g.design.top(),
                    "--gds",
                    gds_path.display(),
                    "--netlist",
                    g.path(physical, "routed.v").display(),
                    "--sdc",
                    prepared(g, "design.sdc").display(),
                    "--json"
                ],
            )?
            .capture(g.path(step, "report.json"))
            .findings();
        g.add(
            step,
            "independent-foundry-referee",
            &["prepare_inputs", physical, "export_gds"],
            [],
            &["report.json"],
            vec![command],
        )?;
        evidence.push(step);
    }
    g.add(
        "report_manufacturability",
        "aggregate-check-evidence",
        &evidence,
        [],
        &["manufacturability.json", "manufacturability.md"],
        vec![],
    )
}

fn signoff(g: &mut Graph, gds: &Path, physical: &'static str) -> Result<()> {
    let bounds = &g.limits.resources;
    let max_input_bytes = bounds.max_file_bytes.min(256 << 20);
    let max_memory_bytes = bounds.memory_mib << 20;
    for (step, suite, rdb, overlay) in [
        ("drc_main", "main", "drc_main.lyrdb", OVERLAYS[0].1),
        ("drc_antenna", "antenna", "drc_antenna.lyrdb", OVERLAYS[1].1),
    ] {
        let command = g
            .command(
                "rustdrc",
                args![
                    "check",
                    "--gds",
                    gds.display(),
                    "--pdk",
                    g.design.pdk.name(),
                    "--top",
                    g.design.top(),
                    "--suite",
                    suite,
                    "--threads",
                    g.threads.min(64),
                    "--max-input-bytes",
                    max_input_bytes,
                    "--max-memory-bytes",
                    max_memory_bytes,
                    "--json",
                    "--out-rdb",
                    g.path(step, rdb).display(),
                    "--out-overlay",
                    g.path(step, overlay).display()
                ],
            )?
            .capture(g.path(step, "report.json"))
            .findings();
        g.add(
            step,
            "check-native-gds-rules",
            &["export_gds"],
            [],
            &["report.json", rdb, overlay],
            vec![command],
        )?;
    }
    let step = "lvs";
    let powered = g.path(step, "powered.v");
    let normalized_cdl = matches!(g.design.pdk, design::Pdk::Ihp | design::Pdk::Sky130);
    let cell_cdl = if normalized_cdl {
        g.path(step, "cell.cdl")
    } else {
        g.assets.cell_cdl.clone()
    };
    let overlay = OVERLAYS[2].1;
    let bounds = &g.limits.resources;
    let mut commands = vec![
        g.road(
            Some(&g.path(physical, "workspace")),
            args![
                "export-verilog",
                "--include-power",
                "--max-output-mib",
                bounds
                    .max_text_bytes
                    .min(bounds.max_log_bytes)
                    .div_ceil(1 << 20),
                "--export-memory-mib",
                bounds.memory_mib
            ],
        )?
        .capture(powered.clone()),
        g.command(
            "rustlvs",
            args![
                "compare",
                "--layout",
                gds.display(),
                "--schematic",
                powered.display(),
                "--cell-cdl",
                cell_cdl.display(),
                "--pdk",
                g.design.pdk.name(),
                "--top",
                g.design.top(),
                "--threads",
                (g.threads / 2).clamp(2, 256).min(g.threads.max(1)),
                "--json",
                "--out-overlay",
                g.path(step, overlay).display()
            ],
        )?
        .with_srams(g.design.infer_sram, SramInputs::Lvs)
        .capture(g.path(step, "report.json"))
        .findings(),
    ];
    for cdl in &g.macros.cdl {
        commands[1].args.extend(args!["--cell-cdl", cdl.display()]);
    }
    let mut lvs_outputs = vec!["powered.v", "report.json", overlay];
    if normalized_cdl {
        lvs_outputs.push("cell.cdl");
    }
    g.add(
        step,
        "compare-gds-with-powered-verilog",
        &["export_gds", physical],
        g.cell_cdl_inputs.clone(),
        &lvs_outputs,
        commands,
    )
}

fn timing(g: &mut Graph, spef: &Path, libraries: &BTreeMap<&str, Vec<PathBuf>>) -> Result<()> {
    let step = "sta";
    let workspace = g.path(step, "workspace");
    let sta_threads = g.threads.clamp(1, 64);
    let driver = args![
        "-w",
        workspace.display(),
        "--threads",
        sta_threads,
        "--format",
        "json"
    ];
    let mut import = [
        driver.clone(),
        args![
            "import",
            "--base-rev",
            "rev0",
            "--netlist",
            g.path(g.physical_stage(), "routed.v").display(),
            "--sdc",
            g.path("prepare_inputs", "design.sdc").display(),
            "--max-spef-mib",
            "256",
            "--max-rc-nets",
            "800000",
            "--max-rc-nodes",
            "4000000",
            "--max-rc-elements",
            "8000000",
            "--max-rc-name-mib",
            "128"
        ],
    ]
    .concat();
    for corner in CORNERS {
        for lib in &libraries[corner] {
            import.extend(args!["--lib", lib.display(), "--corner", corner]);
        }
    }
    import.extend(args!["--spef", spef.display(), "--spef-corner", "tt"]);
    let mut commands = vec![
        g.command("rusteda", [driver, args!["init"]].concat())?
            .capture(g.path(step, "init.json")),
        g.command("rusteda", import)?
            .with_srams(g.design.infer_sram, SramInputs::StaImport)
            .capture(g.path(step, "import.json")),
        g.command(
            "ruststa",
            args![
                "run",
                "-w",
                workspace.display(),
                "--base-rev",
                "rev1",
                "--threads",
                sta_threads,
                "--require-wire-model",
                "spef_rc",
                "--concurrent-corners",
                "--scenario",
                "tt=tt:tt",
                "--scenario",
                "ss=ss:tt",
                "--scenario",
                "ff=ff:tt",
                "--format",
                "json",
                "--max-state-gib",
                (g.limits.resources.memory_mib / 1024).max(1),
                "--max-paths",
                "10",
                "--max-limit-rows",
                g.limits.resources.max_records.min(100_000)
            ],
        )?
        .capture(g.path(step, "sta.json")),
    ];
    let mut outputs = vec!["workspace", "init.json", "import.json", "sta.json"];
    for (corner, file) in [
        ("tt", "report-tt.json"),
        ("ss", "report-ss.json"),
        ("ff", "report-ff.json"),
    ] {
        commands.push(
            g.command(
                "ruststa",
                args![
                    "report",
                    "-w",
                    workspace.display(),
                    "--rev",
                    "rev2",
                    "--corner",
                    corner,
                    "--threads",
                    sta_threads,
                    "--section",
                    "summary",
                    "--section",
                    "limits",
                    "--format",
                    "json"
                ],
            )?
            .capture(g.path(step, file)),
        );
        outputs.push(file);
    }
    g.add(
        step,
        "analyze-extracted-timing",
        &["prepare_inputs", g.physical_stage(), "extract"],
        libraries.values().flatten().cloned(),
        &outputs,
        commands,
    )?;
    let step = "power";
    let mut args = args![
        "power",
        "-w",
        workspace.display(),
        "--rev",
        "rev2",
        "--threads",
        g.threads.min(64),
        "--format",
        "json",
        "--out-rbin",
        g.path(step, "power.rbin").display()
    ];
    let libs: BTreeSet<_> = libraries.values().flatten().cloned().collect();
    for lib in &libraries["tt"] {
        args.extend(args!["--lib", lib.display()]);
    }
    let mut deps = vec!["sta"];
    if let Some(sim) = &g.design.simulation
        && let Some(vcd) = &sim.vcd
        && let Some(scope) = sim.vcd_scope.as_deref().or_else(|| {
            sim.testbench
                .is_none()
                .then(|| sim.top.as_deref().unwrap_or(g.design.top()))
        })
    {
        args.extend(args![
            "--vcd",
            g.dir("sim").join(vcd).display(),
            "--vcd-scope",
            scope
        ]);
        deps.push("sim");
    }
    let command = g
        .command("ruststa", args)?
        .with_srams(g.design.infer_sram, SramInputs::LibertyTt)
        .capture(g.path(step, "report.json"));
    g.add(
        step,
        "estimate-design-power",
        &deps,
        libs,
        &["report.json", "power.rbin"],
        vec![command],
    )
}
