// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{Graph, Invocation, SramInputs, args};
use crate::{design, error::Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

mod verify;

pub(super) const CORNERS: [&str; 3] = ["tt", "ss", "ff"];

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
    verify::verification(graph, libraries, gds)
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
