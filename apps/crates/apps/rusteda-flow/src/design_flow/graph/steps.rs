// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{Graph, Invocation, SramInputs, args};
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
    rtl_sources: BTreeSet<PathBuf>,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
    sram_inputs: Vec<PathBuf>,
) -> Result<()> {
    prepare(graph, gds)?;
    synth(graph, &rtl_sources, libraries)?;
    if graph.design.infer_sram {
        let mut outputs = vec![
            "inventory.json",
            "views",
            "cells.lef",
            "cells.gds",
            "mapped.v",
        ];
        let mut commands = Vec::new();
        if graph.design.pdk == design::Pdk::Ihp {
            outputs.extend(["tech.lef", "rc-nom.json"]);
            commands.push(rc_profile(
                graph,
                &graph.path("compile_srams", "tech.lef"),
                &graph.path("compile_srams", "rc-nom.json"),
                &graph.assets.magic,
            )?);
        }
        graph.add(
            "compile_srams",
            "compile-and-bind-inferred-sram-macros",
            &["prepare_inputs", "synth"],
            sram_inputs.into_iter().chain(gds.iter().cloned()),
            &outputs,
            commands,
        )?;
    }
    if graph.design.lec {
        if graph.design.infer_sram {
            graph.add(
                "lec_models",
                "map-functional-sram-models-for-equivalence",
                &["compile_srams"],
                [graph.assets.liberty["tt"].clone()],
                &["models"],
                vec![],
            )?;
        }
        lec(
            graph,
            "lec",
            graph.mapped_stage(),
            "mapped.v",
            &rtl_sources,
            &libraries["tt"],
        )?;
    }
    let mapped = graph.mapped_stage();
    graph.add(
        "check_netlist_assigns",
        "check-netlist-assigns",
        &[mapped],
        [],
        &["report.json"],
        vec![],
    )?;
    let mut floor_outputs = vec!["floorplan.json", "density-floorplan.json"];
    if graph.design.infer_sram {
        floor_outputs.push("physical.json");
    }
    graph.add(
        "floorplan",
        "resolve-die-core-and-rows",
        &["prepare_inputs", mapped],
        [],
        &floor_outputs,
        vec![],
    )?;
    macro_place(graph)?;
    physical(graph, libraries)?;
    if graph.design.lec {
        lec(
            graph,
            "lec_routed",
            graph.physical_stage(),
            "routed.v",
            &rtl_sources,
            &libraries["tt"],
        )?;
    }
    simulation(graph, &libraries["tt"])?;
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
    let combined_magic = g.design.pdk != design::Pdk::Ihp && a.magic_extract.is_some();
    let magic = if combined_magic {
        p("magic.tech")
    } else {
        a.magic.clone()
    };
    let mut commands = vec![
        g.road(None, map_args)?,
        rc_profile(g, &a.tech_lef, &p("rc-nom.json"), &magic)?,
    ];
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

fn rc_profile(g: &Graph, technology: &Path, output: &Path, magic: &Path) -> Result<Invocation> {
    let a = &g.assets;
    let mut args = args![
        "rc-profile",
        "--pdk",
        g.design.pdk.family(),
        "--corner",
        "nom",
        "--pdk-root",
        a.root.display(),
        "--out",
        output.display(),
        "--rules",
        a.rc_rules.display(),
        "--technology-lef",
        technology.display(),
        "--magic",
        magic.display(),
    ];
    if g.design.pdk == design::Pdk::Ihp
        && let Some(extract) = &a.magic_extract
    {
        args.extend(args!["--magic-extract", extract.display()]);
    }
    g.road(None, args)
}

fn synth(
    g: &mut Graph,
    inputs: &BTreeSet<PathBuf>,
    libraries: &BTreeMap<&str, Vec<PathBuf>>,
) -> Result<()> {
    let mut deps = vec!["prepare_inputs"];
    if g.design.lint {
        let step = "lint";
        let mut args = args![
            "lint",
            "--json",
            "--top",
            g.design.top(),
            "--threads",
            g.threads,
            "--"
        ];
        args.extend(g.rtl.iter().map(|p| p.display().to_string()));
        g.add(
            step,
            "lint-rtl",
            &[],
            inputs.iter().cloned(),
            &["report.json"],
            vec![
                g.command("rustsys", args)?
                    .capture(g.path(step, "report.json"))
                    .findings(),
            ],
        )?;
        deps.push(step);
    }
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
    let mut outputs = vec!["raw.v", "synthesis.json", "mapped.v"];
    if g.design.infer_sram {
        arguments.extend(args![
            "--infer-sram",
            "--sram-manifest",
            g.path(step, "sram/manifest.json").display(),
        ]);
        outputs.push("sram");
    }
    arguments.push("--".into());
    arguments.extend(g.rtl.iter().map(|p| p.display().to_string()));
    g.add(
        step,
        "map-and-normalize-verilog",
        &deps,
        inputs.iter().cloned().chain(libraries["tt"].clone()),
        &outputs,
        vec![g.command("rustsys", arguments)?],
    )
}

fn lec(
    g: &mut Graph,
    step: &'static str,
    netlist: &'static str,
    file: &str,
    rtl_sources: &BTreeSet<PathBuf>,
    libraries: &[PathBuf],
) -> Result<()> {
    let mut outputs = vec!["report.json"];
    let gold = if let [file] = g.rtl.as_slice() {
        file.clone()
    } else {
        outputs.push("gold.sv");
        g.path(step, "gold.sv")
    };
    let mut depends_on = vec![netlist];
    let gate = if g.design.infer_sram {
        depends_on.push("lec_models");
        if netlist != "compile_srams" {
            depends_on.push("compile_srams");
        }
        outputs.push("gate.v");
        g.path(step, "gate.v")
    } else {
        g.path(netlist, file)
    };
    let mut args = args![
        "lec",
        "--json",
        "--top",
        g.design.top(),
        "--threads",
        g.threads,
        "--gold",
        gold.display(),
        "--gate",
        gate.display(),
    ];
    for lib in libraries {
        args.extend(args!["--lib", lib.display()]);
    }
    let command = g
        .command("rustsys", args)?
        .capture(g.path(step, "report.json"))
        .findings();
    g.add(
        step,
        "prove-netlist-equivalent-to-rtl",
        &depends_on,
        rtl_sources.iter().chain(libraries).cloned(),
        &outputs,
        vec![command],
    )
}

fn simulation(g: &mut Graph, libraries: &[PathBuf]) -> Result<()> {
    let (Some(spec), Some(inputs)) = (&g.design.simulation, &g.simulation) else {
        return Ok(());
    };
    let step = "sim";
    let mut args = args![
        "run",
        "--json",
        "--top",
        spec.top.as_deref().unwrap_or(g.design.top())
    ];
    for lib in libraries {
        args.extend(args!["--lib", lib.display()]);
    }
    if let Some(sdf) = &inputs.sdf {
        args.extend(args!["--sdf", sdf.display()]);
        if let Some(corner) = spec.sdf_corner {
            args.extend(args!["--sdf-corner", corner.as_str()]);
        }
        if let Some(scope) = &spec.sdf_scope {
            args.extend(args!["--sdf-scope", scope]);
        }
    }
    let vcd = spec.vcd.as_ref().map(|p| p.to_string_lossy().into_owned());
    let mut outputs = vec!["report.json"];
    if let Some(name) = &vcd {
        args.extend(args![
            "--vcd",
            g.path(step, name).display(),
            "--max-vcd-bytes",
            g.limits.resources.max_file_bytes,
        ]);
        outputs.push(name);
    }
    args.push(g.path(g.physical_stage(), "routed.v").display().to_string());
    args.extend(inputs.testbench.iter().map(|p| p.display().to_string()));
    let command = g
        .command("rustsim", args)?
        .with_srams(g.design.infer_sram, SramInputs::Simulation)
        .capture(g.path(step, "report.json"))
        .findings();
    g.add(
        step,
        "simulate-routed-netlist",
        &[g.physical_stage()],
        inputs
            .inputs
            .iter()
            .chain(libraries)
            .cloned()
            .collect::<Vec<_>>(),
        &outputs,
        vec![command],
    )
}

fn macro_place(g: &mut Graph) -> Result<()> {
    let Some(spec) = g.design.macro_place.as_ref().filter(|spec| spec.enabled) else {
        return Ok(());
    };
    let step = "macro_place";
    let tech = g.tech_lef();
    let base_physical = if g.design.infer_sram {
        g.path("floorplan", "physical.json")
    } else {
        g.path("prepare_inputs", "physical.json")
    };
    let mut args = args![
        "macro-place",
        "--tech-lef",
        tech.display(),
        "--cell-lef",
        g.assets.cell_lef.display(),
    ];
    for macro_lef in &g.lefs[1..] {
        args.extend(args!["--macro-lef", macro_lef.display()]);
    }
    args.extend(args![
        "--netlist",
        g.path(g.mapped_stage(), "mapped.v").display(),
        "--floorplan",
        g.path("floorplan", "floorplan.json").display(),
        "--physical-config",
        base_physical.display(),
    ]);
    if let Some(halo_um) = spec.halo_um {
        args.extend(args!["--halo-um", halo_um]);
    }
    if let Some(channel_um) = spec.channel_um {
        args.extend(args!["--channel-um", channel_um]);
    }
    if let Some(peripheral_weight) = spec.peripheral_weight {
        args.extend(args!["--peripheral-weight", peripheral_weight]);
    }
    if let Some(seed) = spec.seed {
        args.extend(args!["--seed", seed]);
    }
    if let Some(max_clusters) = spec.max_clusters {
        args.extend(args!["--max-clusters", max_clusters]);
    }
    args.extend(args![
        "--out-floorplan",
        g.path(step, "floorplan.json").display(),
        "--out-physical-config",
        g.path(step, "physical.json").display(),
        "--out-report",
        g.path(step, "report.json").display(),
    ]);
    let command = g
        .road(None, args)?
        .with_srams(g.design.infer_sram, SramInputs::MacroLef);
    let external: Vec<_> = [g.assets.tech_lef.clone()]
        .into_iter()
        .chain(g.lefs.iter().cloned())
        .collect();
    g.add(
        step,
        "auto-place-hard-macros",
        &["prepare_inputs", g.mapped_stage(), "floorplan"],
        external,
        &[
            "floorplan.json",
            "physical.json",
            "report.json",
            "density-floorplan.json",
        ],
        vec![command],
    )
}

fn physical(g: &mut Graph, libraries: &BTreeMap<&str, Vec<PathBuf>>) -> Result<()> {
    let p = |g: &Graph, file| g.path("prepare_inputs", file);
    let step = "import_pdk";
    let workspace = g.path(step, "workspace");
    let tech = g.tech_lef();
    let physical_config = if g.design.macro_place_enabled() {
        g.path("macro_place", "physical.json")
    } else if g.design.infer_sram {
        g.path("floorplan", "physical.json")
    } else {
        p(g, "physical.json")
    };
    let command = g
        .road(
            Some(&workspace),
            args![
                "import-pdk",
                "--base-rev",
                "rev0",
                "--tech-lef",
                tech.display(),
                "--cell-lef",
                g.cell_lef().display(),
                "--netlist",
                g.path(g.mapped_stage(), "mapped.v").display(),
                "--floorplan",
                g.path(g.floorplan_stage(), "floorplan.json").display(),
                "--physical-config",
                physical_config.display()
            ],
        )?
        .capture(g.path(step, "import.json"));
    g.add(
        step,
        "import-mapped-design",
        &[
            "prepare_inputs",
            g.mapped_stage(),
            "check_netlist_assigns",
            g.floorplan_stage(),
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
            g.path(g.rc_stage(), "rc-nom.json").display(),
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
            .with_srams(g.design.infer_sram, SramInputs::Resize)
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
    let step = "export_gds";
    let gds_path = g.path(step, "design.gds");
    let cells = if g.design.infer_sram {
        g.path("compile_srams", "cells.gds")
    } else if gds.len() == 1 {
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
    let mut deps = vec!["prepare_inputs", physical];
    if g.design.infer_sram {
        deps.push("compile_srams");
    }
    g.add(
        step,
        "stream-gds-and-inspect-layout",
        &deps,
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
                g.path(g.rc_stage(), "rc-nom.json").display(),
                "--corner",
                "nom",
                "--out",
                spef.display(),
                "--extract-memory-mib",
                g.limits.resources.memory_mib.min(2048),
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
    let cell_cdl = if g.design.pdk == design::Pdk::Ihp {
        g.path(step, "cell.cdl")
    } else {
        g.assets.cell_cdl.clone()
    };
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
                cell_cdl.display(),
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
        .with_srams(g.design.infer_sram, SramInputs::Lvs)
        .capture(g.path(step, "report.json"))
        .findings(),
    ];
    let mut lvs_outputs = vec!["powered.v", "report.json", overlay];
    if g.design.pdk == design::Pdk::Ihp {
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
