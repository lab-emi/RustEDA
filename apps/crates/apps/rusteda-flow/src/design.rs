// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! The bounded, declarative RTL-to-GDS design input.

#![deny(unsafe_code)]

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

const CONFIG_BYTES: u64 = 1 << 20;
const MAX_DISCOVERY_ENTRIES: usize = 4096;
pub const DESIGN_SCHEMA: &str = "rusteda.design.v1";
pub(crate) const REPORT_SCHEMA: &str = "rusteda.v1";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Pdk {
    #[serde(rename = "ihp-sg13g2", alias = "ihp")]
    Ihp,
    #[serde(rename = "sky130A", alias = "sky130")]
    Sky130,
    #[serde(rename = "gf180mcuD", alias = "gf180")]
    Gf180,
}

impl Pdk {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ihp => "ihp-sg13g2",
            Self::Sky130 => "sky130A",
            Self::Gf180 => "gf180mcuD",
        }
    }

    pub fn default_scl(self) -> &'static str {
        match self {
            Self::Ihp => "sg13g2_stdcell",
            Self::Sky130 => "sky130_fd_sc_hd",
            Self::Gf180 => "gf180mcu_fd_sc_mcu7t5v0",
        }
    }

    pub(crate) fn layout_preset(self) -> &'static str {
        match self {
            Self::Ihp => "ihp-sg13g2",
            Self::Sky130 => "sky130a",
            Self::Gf180 => "gf180mcu-d",
        }
    }

    pub(crate) fn family(self) -> &'static str {
        match self {
            Self::Ihp => "ihp",
            Self::Sky130 => "sky130",
            Self::Gf180 => "gf180",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum VerifyMode {
    #[default]
    Native,
    Referee,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOverrides {
    pub rustsys: Option<PathBuf>,
    pub rustsram: Option<PathBuf>,
    pub rustsim: Option<PathBuf>,
    pub rustroad: Option<PathBuf>,
    pub ruststa: Option<PathBuf>,
    pub rustrcx: Option<PathBuf>,
    pub rustems: Option<PathBuf>,
    pub rustlayout: Option<PathBuf>,
    pub rustdrc: Option<PathBuf>,
    pub rustlvs: Option<PathBuf>,
    /// Native workspace driver used to prepare the RustSTA input revision.
    pub rusteda: Option<PathBuf>,
    /// Independent native executable that emits a referee check report.
    pub referee: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SdfCorner {
    Min,
    Typ,
    Max,
}

impl SdfCorner {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Typ => "typ",
            Self::Max => "max",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimulationSpec {
    pub testbench: Option<PathBuf>,
    /// Defaults to the design top when no testbench is supplied.
    #[serde(alias = "top_module")]
    pub top: Option<String>,
    pub sdf: Option<PathBuf>,
    pub sdf_corner: Option<SdfCorner>,
    pub sdf_scope: Option<String>,
    /// Path within the simulation artifact directory.
    pub vcd: Option<PathBuf>,
    /// Slash-separated path to the design instance in the VCD.
    pub vcd_scope: Option<String>,
}

impl SimulationSpec {
    pub fn validate_config(&self) -> Result<()> {
        self.validate()
    }

    fn validate(&self) -> Result<()> {
        let valid_scope = |scope: &str, delimiter| {
            scope.len() <= 4096
                && scope.split(delimiter).count() <= 64
                && scope.split(delimiter).all(identifier)
        };
        let valid_path = |path: &PathBuf| {
            path.to_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 4096 && !s.contains('\0'))
        };
        if self.testbench.is_some() && self.top.is_none()
            || self.top.as_deref().is_some_and(|top| !identifier(top))
            || self
                .testbench
                .iter()
                .chain(&self.sdf)
                .any(|p| !valid_path(p))
            || self.sdf.is_none() && (self.sdf_corner.is_some() || self.sdf_scope.is_some())
            || self.vcd.is_none() && self.vcd_scope.is_some()
            || self
                .sdf_scope
                .as_deref()
                .is_some_and(|scope| !valid_scope(scope, '.') && !valid_scope(scope, '/'))
            || self
                .vcd_scope
                .as_deref()
                .is_some_and(|scope| !valid_scope(scope, '/'))
            || self.vcd.as_ref().is_some_and(|path| {
                !valid_path(path)
                    || path.extension().is_none_or(|ext| ext != "vcd")
                    || path
                        .components()
                        .any(|component| !matches!(component, std::path::Component::Normal(_)))
                    || path.starts_with("command-1")
            })
        {
            return Err(Error::new(
                "DESIGN_SIMULATION",
                "invalid simulation settings",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacroPlaceSpec {
    pub enabled: bool,
    pub halo_um: Option<f64>,
    pub channel_um: Option<f64>,
    pub peripheral_weight: Option<f64>,
    pub seed: Option<u64>,
    pub max_clusters: Option<usize>,
}

impl MacroPlaceSpec {
    pub fn validate_config(&self) -> Result<()> {
        self.validate()
    }

    fn validate(&self) -> Result<()> {
        if self
            .halo_um
            .is_some_and(|v| !v.is_finite() || !(0.0..=10_000.0).contains(&v))
            || self
                .channel_um
                .is_some_and(|v| !v.is_finite() || !(0.0..=10_000.0).contains(&v))
            || self
                .peripheral_weight
                .is_some_and(|v| !v.is_finite() || !(0.0..=1_000.0).contains(&v))
            || self
                .max_clusters
                .is_some_and(|n| !(1..=100_000).contains(&n))
        {
            return Err(Error::new(
                "DESIGN_MACRO_PLACE",
                "invalid macro_place settings",
            ));
        }
        Ok(())
    }
}

fn validate_ir_by_default() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PdnSpec {
    pub spec: Option<PathBuf>,
    #[serde(default = "validate_ir_by_default")]
    pub validate_ir: bool,
}

impl Default for PdnSpec {
    fn default() -> Self {
        Self {
            spec: None,
            validate_ir: true,
        }
    }
}

impl PdnSpec {
    pub fn validate_config(&self) -> Result<()> {
        self.validate()
    }

    fn validate(&self) -> Result<()> {
        if self.spec.as_ref().is_some_and(|p| {
            p.to_str()
                .is_none_or(|s| s.is_empty() || s.len() > 4096 || s.contains('\0'))
        }) {
            return Err(Error::new("DESIGN_PDN", "invalid pdn spec path"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub enum MacroOrientation {
    #[default]
    N,
    FS,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MacroPlacement {
    pub origin_um: [f64; 2],
    #[serde(default)]
    pub orientation: MacroOrientation,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MacroSpec {
    #[serde(default, alias = "name")]
    pub master: String,
    #[serde(rename = "abstract", skip_serializing_if = "Option::is_none")]
    pub abstract_manifest: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lef: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gds: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liberty: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cdl: Option<String>,
    pub liberty_ss: Option<PathBuf>,
    pub liberty_ff: Option<PathBuf>,
    #[serde(default)]
    pub placements: BTreeMap<String, MacroPlacement>,
    #[serde(default)]
    pub pin_buses: BTreeMap<String, [i32; 2]>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceLimits {
    pub timeout_secs: u64,
    pub memory_mib: u64,
    pub max_file_bytes: u64,
    pub max_input_bytes: u64,
    pub max_log_bytes: u64,
    pub max_text_bytes: u64,
    pub max_tokens: usize,
    pub max_records: usize,
    pub max_rows: usize,
    pub max_route_expansions: usize,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            timeout_secs: 180,
            memory_mib: 4096,
            max_file_bytes: 512 << 20,
            max_input_bytes: 4 << 30,
            max_log_bytes: 64 << 20,
            max_text_bytes: 64 << 20,
            max_tokens: 8_000_000,
            max_records: 1_000_000,
            max_rows: 100_000,
            max_route_expansions: 4_000_000,
        }
    }
}

impl ResourceLimits {
    pub(crate) fn validate(&self) -> Result<()> {
        if !(1..=86400).contains(&self.timeout_secs)
            || !(256..=65536).contains(&self.memory_mib)
            || !(1..=2 << 30).contains(&self.max_file_bytes)
            || !(self.max_file_bytes..=16 << 30).contains(&self.max_input_bytes)
            || !(1024..=self.max_file_bytes.min(256 << 20)).contains(&self.max_log_bytes)
            || !(1..=self.max_file_bytes.min(256 << 20)).contains(&self.max_text_bytes)
            || !(1..=16_000_000).contains(&self.max_tokens)
            || !(1..=4_000_000).contains(&self.max_records)
            || !(1..=100_000).contains(&self.max_rows)
            || !(1..=100_000_000).contains(&self.max_route_expansions)
        {
            return Err(Error::new(
                "DESIGN_LIMITS",
                "resource limits are outside their supported bounds",
            ));
        }
        Ok(())
    }

    pub(crate) fn records(&self, count: usize, what: &str) -> Result<()> {
        if count > self.max_records {
            return Err(Error::new(
                "DESIGN_BUDGET",
                format!("{what} exceeds the record limit"),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesignLimits {
    pub resources: ResourceLimits,
    /// Optional per-stage timeout, in seconds.
    pub timeout_secs: Option<u64>,
    pub max_wirelength_um: Option<f64>,
    pub max_disconnected_pins: usize,
    pub max_density_percent: Option<f64>,
    pub max_ir_drop_percent: Option<f64>,
    pub allow_const_assigns: bool,
}

impl DesignLimits {
    pub(crate) fn validate(&self) -> Result<()> {
        self.resources.validate()?;
        if self.timeout_secs.is_some_and(|v| !(1..=86400).contains(&v))
            || self.max_disconnected_pins > self.resources.max_records
            || [
                self.max_wirelength_um,
                self.max_density_percent,
                self.max_ir_drop_percent,
            ]
            .into_iter()
            .flatten()
            .any(|v| !v.is_finite() || v < 0.0)
            || self
                .max_density_percent
                .is_some_and(|v| !(1.0..=95.0).contains(&v) || v.fract() != 0.0)
        {
            return Err(Error::new(
                "DESIGN_LIMITS",
                "invalid timeout or check threshold",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub schema: String,
    pub design_name: String,
    #[serde(alias = "top")]
    pub top_module: Option<String>,
    pub rtl_files: Vec<PathBuf>,
    pub pdk: Pdk,
    pub scl: Option<String>,
    pub pdk_root: Option<PathBuf>,
    pub cell_cdl: Option<PathBuf>,
    pub sdc: Option<PathBuf>,
    pub clock_port: Option<String>,
    pub clock_period_ns: f64,
    pub reset_port: Option<String>,
    #[serde(default)]
    pub reset_ports: Vec<String>,
    pub die_area: Option<[f64; 4]>,
    pub core_area: Option<[f64; 4]>,
    pub core_utilization: Option<f64>,
    #[serde(default)]
    pub macros: Vec<MacroSpec>,
    /// Explicitly allow stamped GDS previews for unverified abstracts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
    #[serde(default)]
    pub verify_mode: VerifyMode,
    pub threads: Option<usize>,
    /// Optional default compute accelerator (`cpu`, `gpu`, `auto`, `metal`, `cuda`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub tools: Option<ToolOverrides>,
    pub limits: Option<DesignLimits>,
    #[serde(default)]
    pub resize: bool,
    #[serde(default = "close_antenna_by_default")]
    pub close_antenna: bool,
    #[serde(default)]
    pub layout_render: bool,
    #[serde(default)]
    pub infer_sram: bool,
    /// Optional fixed placements for inferred instances, addressed by RTL hierarchy.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sram_placements: BTreeMap<String, MacroPlacement>,
    #[serde(default)]
    pub lint: bool,
    #[serde(default)]
    pub lec: bool,
    #[serde(default)]
    pub simulation: Option<SimulationSpec>,
    #[serde(default)]
    pub macro_place: Option<MacroPlaceSpec>,
    #[serde(default)]
    pub pdn: Option<PdnSpec>,
}

fn close_antenna_by_default() -> bool {
    true
}

impl Design {
    pub fn load(path: &Path) -> Result<Self> {
        let design: Self = serde_json::from_slice(&read_bytes(path, CONFIG_BYTES)?)
            .map_err(|e| Error::new("DESIGN_SCHEMA", format!("{}: {e}", path.display())))?;
        design.validate()?;
        Ok(design)
    }

    pub fn top(&self) -> &str {
        self.top_module.as_deref().unwrap_or(&self.design_name)
    }

    pub fn scl(&self) -> &str {
        self.scl.as_deref().unwrap_or(self.pdk.default_scl())
    }

    pub fn validate_config(&self) -> Result<()> {
        self.validate()
    }

    fn validate(&self) -> Result<()> {
        if self.schema != DESIGN_SCHEMA {
            return Err(Error::new(
                "DESIGN_SCHEMA",
                format!("expected {DESIGN_SCHEMA}"),
            ));
        }
        let invalid = |message: &str| Error::new("DESIGN_CONFIG", message);
        if !identifier(&self.design_name) || !identifier(self.top()) || !identifier(self.scl()) {
            return Err(invalid(
                "design_name, top_module and scl must be identifiers",
            ));
        }
        if !(1..=128).contains(&self.rtl_files.len()) {
            return Err(invalid("rtl_files must contain 1 to 128 paths"));
        }
        if self
            .clock_port
            .iter()
            .chain(&self.reset_port)
            .chain(&self.reset_ports)
            .any(|p| !identifier(p))
            || self.reset_ports.len() > 64
            || !self.clock_period_ns.is_finite()
            || !(0.0..=1e9).contains(&self.clock_period_ns)
            || self.clock_period_ns == 0.0
        {
            return Err(invalid("invalid clock or reset configuration"));
        }
        if self.sdc.is_none() && self.clock_port.is_none() {
            return Err(invalid(
                "clock_port is required to generate constraints when sdc is omitted",
            ));
        }
        let resets: BTreeSet<_> = self.reset_port.iter().chain(&self.reset_ports).collect();
        if resets.len() != self.reset_ports.len() + usize::from(self.reset_port.is_some())
            || self.clock_port.as_ref().is_some_and(|p| resets.contains(p))
        {
            return Err(invalid("clock and reset port names must be distinct"));
        }
        for area in [self.die_area, self.core_area].into_iter().flatten() {
            if area.iter().any(|v| !coordinate(*v)) || area[0] >= area[2] || area[1] >= area[3] {
                return Err(invalid(
                    "die_area and core_area must be ordered finite rectangles in microns",
                ));
            }
        }
        if let (Some(die), Some(core)) = (self.die_area, self.core_area)
            && (core[0] < die[0] || core[1] < die[1] || core[2] > die[2] || core[3] > die[3])
        {
            return Err(invalid("core_area must fit in die_area"));
        }
        if self
            .core_utilization
            .is_some_and(|v| !v.is_finite() || v <= 0.0 || v > 100.0)
        {
            return Err(invalid(
                "core_utilization must be a positive fraction or percent",
            ));
        }
        if self.macros.len() > 256 {
            return Err(invalid("at most 256 macro masters are supported"));
        }
        let mut masters = BTreeSet::new();
        let mut names = BTreeSet::new();
        for m in &self.macros {
            let explicit = [&m.lef, &m.gds, &m.liberty];
            let valid_views = match &m.abstract_manifest {
                Some(path) => {
                    !path.as_os_str().is_empty()
                        && explicit.into_iter().all(Option::is_none)
                        && m.liberty_ss.is_none()
                        && m.liberty_ff.is_none()
                        && m.cdl.is_none()
                }
                None => {
                    !m.master.is_empty()
                        && explicit
                            .into_iter()
                            .all(|p| p.as_ref().is_some_and(|p| !p.as_os_str().is_empty()))
                }
            };
            if !valid_views {
                return Err(invalid(
                    "provide either a macro abstract or explicit master, lef, gds and liberty views",
                ));
            }
            if (!m.master.is_empty() && (!identifier(&m.master) || !masters.insert(&m.master)))
                || m.placements.len() > 256
                || m.pin_buses.len() > 256
                || m.placements.iter().any(|(name, p)| {
                    !identifier(name)
                        || !names.insert(name)
                        || !p.origin_um.into_iter().all(coordinate)
                })
                || m.pin_buses
                    .iter()
                    .any(|(pin, [a, b])| !identifier(pin) || a.abs_diff(*b) >= 65536)
            {
                return Err(invalid(
                    "invalid macro master, placement or pin-bus binding",
                ));
            }
        }
        if self.sram_placements.len() > 256
            || self.sram_placements.iter().any(|(name, placement)| {
                !sram_instance_name(name)
                    || names.contains(name)
                    || !placement.origin_um.into_iter().all(coordinate)
            })
        {
            return Err(invalid("invalid inferred SRAM placement"));
        }
        if let Some(threads) = self.threads {
            validate_threads(threads)?;
        }
        if let Some(ref dev) = self.device
            && rusteda_compute::device::DeviceChoice::parse(dev).is_none()
        {
            return Err(invalid("device must be one of cpu, gpu, auto, metal, cuda"));
        }
        if let Some(limits) = &self.limits {
            limits.validate()?;
        }
        if let Some(simulation) = &self.simulation {
            simulation.validate()?;
        }
        if let Some(macro_place) = &self.macro_place {
            macro_place.validate()?;
        }
        if let Some(pdn) = &self.pdn {
            pdn.validate()?;
        }
        Ok(())
    }

    pub(crate) fn macro_place_enabled(&self) -> bool {
        self.macro_place.as_ref().is_some_and(|spec| spec.enabled)
    }

    pub(crate) fn pdn_enabled(&self) -> bool {
        self.pdn.as_ref().is_some_and(|spec| spec.spec.is_some())
    }

    pub(crate) fn utilization(&self) -> f64 {
        let utilization = self.core_utilization.unwrap_or(match self.pdk {
            Pdk::Sky130 => 0.24,
            _ => 0.35,
        });
        if utilization > 1.0 {
            utilization / 100.0
        } else {
            utilization
        }
    }
}

pub(crate) fn validate_threads(value: usize) -> Result<()> {
    if !(1..=1024).contains(&value) {
        return Err(Error::new(
            "DESIGN_THREADS",
            "threads must be between 1 and 1024",
        ));
    }
    Ok(())
}

pub(crate) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 255
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
}

pub(crate) fn sram_instance_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 4096
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn coordinate(x: f64) -> bool {
    x.is_finite() && x.abs() <= 1_000_000.0
}

pub(crate) fn regular(path: &Path) -> Result<PathBuf> {
    let resolved = fs::canonicalize(path)
        .map_err(|e| Error::new("DESIGN_INPUT", format!("{}: {e}", path.display())))?;
    if !resolved.is_file() || resolved.to_str().is_none_or(|s| s.len() > 4096) {
        return Err(Error::new(
            "DESIGN_INPUT",
            format!(
                "expected a regular file with a bounded UTF-8 path: {}",
                path.display()
            ),
        ));
    }
    Ok(resolved)
}

pub(crate) fn resolve(base: &Path, path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(Error::new("DESIGN_INPUT", "empty file path"));
    }
    regular(&base.join(path))
}

pub(crate) fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)
        .map_err(|e| Error::new("DESIGN_INPUT", format!("{}: {e}", path.display())))?;
    if !meta.is_file() || meta.len() > limit {
        return Err(Error::new(
            "DESIGN_BUDGET",
            format!("file outside byte limit: {}", path.display()),
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() || bytes.len() as u64 > limit {
        return Err(Error::new(
            "DESIGN_INPUT",
            format!("file changed while reading: {}", path.display()),
        ));
    }
    Ok(bytes)
}

pub(crate) fn read_text(path: &Path, bounds: &ResourceLimits) -> Result<String> {
    String::from_utf8(read_bytes(path, bounds.max_text_bytes)?)
        .map_err(|_| Error::new("DESIGN_INPUT", format!("not UTF-8: {}", path.display())))
}

/// Sorted, bounded traversal of the packaging directories, stopping at PDK roots.
/// PDK-internal library directories are never crawled.
pub(crate) fn discover_pdk(pdk: Pdk, scl: &str, explicit: Option<PathBuf>) -> Result<PathBuf> {
    let roots = match explicit {
        Some(root) => vec![root],
        None => env::var_os("PDK_ROOT")
            .into_iter()
            .map(PathBuf::from)
            .chain(env::var_os("HOME").map(|home| PathBuf::from(home).join("pdks")))
            .collect(),
    };
    for root in &roots {
        if let Some(path) = find_pdk(root, pdk, scl)? {
            return Ok(path);
        }
    }
    Err(Error::new(
        "PDK_UNAVAILABLE",
        format!(
            "cannot find {} with library {scl} under {:?}; set pdk_root or PDK_ROOT",
            pdk.name(),
            roots
        ),
    ))
}

fn find_pdk(root: &Path, pdk: Pdk, scl: &str) -> Result<Option<PathBuf>> {
    let mut queue = VecDeque::from([(root.to_path_buf(), 0)]);
    let mut visited = BTreeSet::new();
    let mut entries = 0usize;
    while let Some((path, depth)) = queue.pop_front() {
        let Ok(resolved) = fs::canonicalize(&path) else {
            continue;
        };
        if !resolved.is_dir() || !visited.insert(resolved.clone()) {
            continue;
        }
        if (depth == 0
            || path.file_name().is_some_and(|name| name == pdk.name())
            || resolved.file_name().is_some_and(|name| name == pdk.name()))
            && resolved.join("libs.ref").join(scl).is_dir()
        {
            return Ok(Some(resolved));
        }
        if depth == 10 || resolved.join("libs.ref").is_dir() {
            continue;
        }
        let mut children = Vec::new();
        for entry in fs::read_dir(resolved)? {
            let entry = entry?;
            entries += 1;
            if entries > MAX_DISCOVERY_ENTRIES {
                return Err(Error::new(
                    "PDK_DISCOVERY_BUDGET",
                    "too many PDK packaging entries; supply pdk_root",
                ));
            }
            if entry.path().is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
                children.push(entry.path());
            }
        }
        children.sort();
        queue.extend(children.into_iter().map(|child| (child, depth + 1)));
    }
    Ok(None)
}
