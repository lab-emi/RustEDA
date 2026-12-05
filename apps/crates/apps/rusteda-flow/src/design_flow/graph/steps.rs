// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{Graph, Invocation, args};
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

const CORNERS: [&str; 3] = ["tt", "ss", "ff"];

pub(super) fn compile(
    graph: &mut Graph,
    gds: &[PathBuf],
    rtl: &[PathBuf],
    rtl_sources: BTreeSet<PathBuf>,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
) -> Result<()> {
    prepare(graph, gds)?;
    synth(graph, rtl, rtl_sources, libraries)?;
    physical(graph, libraries)?;
    verification(graph, libraries, gds)
}

fn prepare(g: &mut Graph, gds: &[PathBuf]) -> Result<()> {
    let step = "prepare_inputs";
    let p = |name| g.path(step, name);
    let a = &g.assets;
    let mut map_args = args![
        "gds-layer-map",
        "--map",
        a.gds_map.display(),
        "--technology-lef",
        a.tech_lef.display(),
        "--pdk",
        g.design.pdk.name(),
        "--library",
        g.design.scl(),
        "--out",
        p("layer-map.json").display()
    ];
    for layer in &g.tech.gds_layers {
        map_args.extend(args!["--layer", layer]);
    }
    let mut rc_args = args![
        "rc-profile",
        "--pdk",
        g.design.pdk.family(),
        "--corner",
        "nom",
        "--pdk-root",
        a.root.display(),
        "--out",
        p("rc-nom.json").display(),
        "--rules",
        a.rc_rules.display(),
        "--technology-lef",
        a.tech_lef.display()
    ];
    let combined_magic = g.design.pdk != design::Pdk::Ihp && a.magic_extract.is_some();
    if g.design.pdk == design::Pdk::Ihp
        && let Some(extract) = &a.magic_extract
    {
        rc_args.extend(args!["--magic-extract", extract.display()]);
    }
    let magic = if combined_magic {
        p("magic.tech")
    } else {
        a.magic.clone()
    };
    rc_args.extend(args!["--magic", magic.display()]);
    let mut commands = vec![g.road(None, map_args)?, g.road(None, rc_args)?];
    let mut names = vec![
        "cells.lef",
        "layer-map.json",
        "rc-nom.json",
        "ir-tech.json",
        "design.sdc",
        "routing.json",
        "physical.json",
        "floorplan.json",
    ];
    if g.clock.is_some() {
        names.push("cts.sdc");
    }
    if combined_magic {
        names.push("magic.tech");
    }
    if gds.len() > 1 {
        let mut bundle = args!["bundle-cell-gds", "--out", p("cells.gds").display()];
        for gds in gds {
            bundle.extend(args!["--gds", gds.display()]);
        }
        commands.push(g.road(None, bundle)?);
        names.push("cells.gds");
    }
    let inputs: Vec<_> = a
        .inputs()
        .map(Path::to_path_buf)
        .chain(g.lefs.clone())
        .chain(gds.iter().cloned())
        .chain(g.sdc_source.iter().cloned())
        .collect();
    g.add(
        step,
        "prepare-pdk-and-constraints",
        &[],
        inputs,
        &names,
        commands,
    )
}

fn synth(
    g: &mut Graph,
    rtl: &[PathBuf],
    inputs: BTreeSet<PathBuf>,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
) -> Result<()> {
    let step = "synth";
    let mut arguments = args![
        "synth",
        "--top",
        g.design.top(),
        "--threads",
        g.threads,
        "--out",
        g.path(step, "raw.v").display(),
        "--report",
        g.path(step, "synthesis.json").display(),
        "--print",
        "none",
        "--effort",
        "low",
        "--goal",
        "area"
    ];
    for path in &libraries["tt"] {
        arguments.extend(args!["--lib", path.display()]);
    }
    arguments.push("--".into());
    arguments.extend(rtl.iter().map(|p| p.display().to_string()));
    g.add(
        step,
        "map-and-normalize-verilog",
        &["prepare_inputs"],
        inputs.into_iter().chain(libraries["tt"].clone()),
        &["raw.v", "synthesis.json", "mapped.v"],
        vec![g.command("rustsys", arguments)?],
    )?;
    g.add(
        "check_netlist_assigns",
        "check-netlist-assigns",
        &["synth"],
        [],
        &["report.json"],
        vec![],
    )?;
    g.add(
        "floorplan",
        "resolve-die-core-and-rows",
        &["prepare_inputs", "synth"],
        [],
        &["floorplan.json", "density-floorplan.json"],
        vec![],
    )
}

fn physical(g: &mut Graph, libraries: &BTreeMap<&str, Vec<PathBuf>>) -> Result<()> {
    let p = |g: &Graph, file| g.path("prepare_inputs", file);
    let step = "import_pdk";
    let workspace = g.path(step, "workspace");
    let command = g
        .road(
            Some(&workspace),
            args![
                "import-pdk",
                "--base-rev",
                "rev0",
                "--tech-lef",
                g.assets.tech_lef.display(),
                "--cell-lef",
                p(g, "cells.lef").display(),
                "--netlist",
                g.path("synth", "mapped.v").display(),
                "--floorplan",
                g.path("floorplan", "floorplan.json").display(),
                "--physical-config",
                p(g, "physical.json").display()
            ],
        )?
        .capture(g.path(step, "import.json"));
    g.add(
        step,
        "import-mapped-design",
        &[
            "prepare_inputs",
            "synth",
            "check_netlist_assigns",
            "floorplan",
        ],
        [g.assets.tech_lef.clone()],
        &["workspace", "import.json"],
        vec![command],
    )?;
    let step = "place";
    let command = g
        .road(
            Some(&g.path(step, "workspace")),
            args!["place", "--base-rev", "rev1"],
        )?
        .capture(g.path(step, "placement.json"));
    g.add(
        step,
        "place-cells-and-supply-grid",
        &["import_pdk"],
        [],
        &["workspace", "placement.json"],
        vec![command],
    )?;

    let step = "cts";
    let (commands, mut revision) = if g.clock.is_some() {
        (
            vec![
                g.road(
                    Some(&g.path(step, "workspace")),
                    args![
                        "clock-tree",
                        "--base-rev",
                        "rev2",
                        "--sdc",
                        p(g, "cts.sdc").display()
                    ],
                )?
                .capture(g.path(step, "cts.json")),
            ],
            3,
        )
    } else {
        (vec![], 2)
    };
    g.add(
        step,
        "build-primary-clock-tree",
        &["prepare_inputs", "place"],
        [],
        &["workspace", "cts.json"],
        commands,
    )?;
    let mut prior = step;
    if g.design.resize {
        let step = "resize";
        let phase = if g.clock.is_some() {
            "post-cts"
        } else {
            "post-place"
        };
        let mut args = args![
            "resize",
            "--base-rev",
            format!("rev{revision}"),
            "--phase",
            phase,
            "--sdc",
            p(g, "design.sdc").display(),
            "--rc-profile",
            p(g, "rc-nom.json").display(),
            "--repair-drv",
            "--repair-setup",
            "--repair-hold",
            "--json"
        ];
        for corner in CORNERS {
            for library in &libraries[corner] {
                args.extend(args!["--lib", format!("{corner}={}", library.display())]);
            }
        }
        let command = g
            .road(Some(&g.path(step, "workspace")), args)?
            .capture(g.path(step, "resize.json"));
        g.add(
            step,
            "resize-and-legalize",
            &["prepare_inputs", prior],
            libraries.values().flatten().cloned(),
            &["workspace", "resize.json"],
            vec![command],
        )?;
        revision += 1;
        prior = step;
    }
    let step = "route";
    let work = g.path(step, "workspace");
    let route = g
        .road(
            Some(&work),
            args![
                "route",
                "--base-rev",
                format!("rev{revision}"),
                "--scope",
                "all",
                "--config",
                p(g, "routing.json").display()
            ],
        )?
        .capture(g.path(step, "route.json"));
    let mut commands = vec![route];
    commands.extend(physical_exports(g, step)?);
    g.add(
        step,
        "route-and-export-physical-design",
        &["prepare_inputs", prior],
        [],
        &["workspace", "route.json", "routed.def", "routed.v"],
        commands,
    )?;
    if g.design.close_antenna {
        let step = "close_antenna";
        let command = g
            .road(
                Some(&g.path(step, "workspace")),
                args![
                    "close-antenna",
                    "--base-rev",
                    format!("rev{}", revision + 1),
                    "--pdk",
                    g.design.pdk.family(),
                    "--routing-config",
                    p(g, "routing.json").display(),
                    "--json"
                ],
            )?
            .capture(g.path(step, "report.json"));
        let mut commands = vec![command];
        commands.extend(physical_exports(g, step)?);
        g.add(
            step,
            "repair-routed-process-antenna",
            &["prepare_inputs", "route"],
            [],
            &["workspace", "report.json", "routed.def", "routed.v"],
            commands,
        )?;
    }
    Ok(())
}

fn physical_exports(g: &Graph, step: &str) -> Result<[Invocation; 2]> {
    let work = g.path(step, "workspace");
    Ok([
        g.road(Some(&work), args!["export-def"])?
            .capture(g.path(step, "routed.def")),
        g.road(Some(&work), args!["export-verilog"])?
            .capture(g.path(step, "routed.v")),
    ])
}

fn verification(
    g: &mut Graph,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
    gds: &[PathBuf],
) -> Result<()> {
    let physical = g.physical_stage();
    let route = g.path(physical, "workspace");
    let prepared = |g: &Graph, name| g.path("prepare_inputs", name);
    let pdk = g.design.pdk;
    for (name, action, deps) in [
        (
            "check_disconnected_pins",
            "check-disconnected-pins",
            &["prepare_inputs", physical][..],
        ),
        (
            "report_wirelength",
            "report-wirelength",
            &["prepare_inputs", physical],
        ),
        (
            "report_cell_frequency",
            "report-cell-frequency",
            &["prepare_inputs", physical],
        ),
    ] {
        g.add(name, action, deps, [], &["report.json"], vec![])?;
    }
    let step = "export_gds";
    let gds_path = g.path(step, "design.gds");
    let cells = if gds.len() == 1 {
        gds[0].clone()
    } else {
        prepared(g, "cells.gds")
    };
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
    g.add(
        step,
        "stream-gds-and-inspect-layout",
        &["prepare_inputs", physical],
        gds.iter().cloned(),
        &["design.gds", "export.json", "layout.json"],
        commands,
    )?;
    signoff(g, &gds_path, physical)?;

    let step = "extract";
    let spef = g.path(step, "design.nom.spef");
    let extract = g
        .road(
            Some(&route),
            args![
                "extract",
                "--rc-profile",
                prepared(g, "rc-nom.json").display(),
                "--corner",
                "nom",
                "--out",
                spef.display(),
                "--extract-memory-mib",
                g.limits.resources.memory_mib.min(2048)
            ],
        )?
        .capture(g.path(step, "extraction.json"));
    g.add(
        step,
        "extract-nominal-spef",
        &["prepare_inputs", physical],
        [],
        &["design.nom.spef", "extraction.json"],
        vec![extract],
    )?;
    timing(g, &spef, libraries)?;

    let step = "ir_drop";
    let mut commands = Vec::new();
    for (rail, file) in [("VDD", "power.json"), ("VSS", "ground.json")] {
        let mut args = args![
            "ir-drop",
            "--net",
            rail,
            "--tech",
            prepared(g, "ir-tech.json").display(),
            "--power-rbin",
            g.path("power", "power.rbin").display(),
            "--power-corner",
            "tt",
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
        &["power.json", "ground.json"],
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
                prepared(g, "cells.lef").display(),
                "--floorplan",
                g.path("floorplan", "density-floorplan.json").display(),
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
        &["prepare_inputs", "floorplan", physical],
        [],
        &["report.json"],
        vec![command],
    )?;
    let step = "check_latchup";
    let command = g
        .road(
            None,
            args![
                "check-latchup",
                "--pdk",
                pdk.layout_preset(),
                "--gds",
                gds_path.display(),
                "--top",
                g.design.top(),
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
    let overlay = OVERLAYS[2].1;
    let bounds = &g.limits.resources;
    let commands = vec![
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
                g.assets.cell_cdl.display(),
                "--pdk",
                g.design.pdk.name(),
                "--top",
                g.design.top(),
                "--threads",
                g.threads.min(256),
                "--json",
                "--out-overlay",
                g.path(step, overlay).display()
            ],
        )?
        .capture(g.path(step, "report.json"))
        .findings(),
    ];
    g.add(
        step,
        "compare-gds-with-powered-verilog",
        &["export_gds", physical],
        g.cell_cdl_inputs.clone(),
        &["powered.v", "report.json", overlay],
        commands,
    )
}

fn timing(g: &mut Graph, spef: &Path, libraries: &BTreeMap<&str, Vec<PathBuf>>) -> Result<()> {
    let step = "sta";
    let workspace = g.path(step, "workspace");
    let driver = args![
        "-w",
        workspace.display(),
        "--threads",
        g.threads,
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
            g.path("prepare_inputs", "design.sdc").display()
        ],
    ]
    .concat();
    for corner in CORNERS {
        for lib in &libraries[corner] {
            import.extend(args!["--lib", lib.display(), "--corner", corner]);
        }
        import.extend(args!["--spef", spef.display(), "--spef-corner", corner]);
    }
    let mut commands = vec![
        g.command("rusteda", [driver, args!["init"]].concat())?
            .capture(g.path(step, "init.json")),
        g.command("rusteda", import)?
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
                g.threads,
                "--require-wire-model",
                "spef_rc",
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
                    g.threads,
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
        g.threads,
        "--format",
        "json",
        "--out-rbin",
        g.path(step, "power.rbin").display()
    ];
    let libs: BTreeSet<_> = libraries.values().flatten().cloned().collect();
    for lib in &libraries["tt"] {
        args.extend(args!["--lib", lib.display()]);
    }
    let command = g
        .command("ruststa", args)?
        .capture(g.path(step, "report.json"));
    g.add(
        step,
        "estimate-vectorless-power",
        &["sta"],
        libs,
        &["report.json", "power.rbin"],
        vec![command],
    )
}
