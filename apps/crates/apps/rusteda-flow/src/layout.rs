// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! RustLayout commands and the verification contract for their stdout receipts.

#![deny(unsafe_code)]

use crate::{
    config::relative_output,
    error::{Error, Result},
    exec::manifest::{Command, handle},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub const TOOL: &str = "rustlayout";
pub const RENDER_REPORT: &str = "layout_render_report";
pub const XOR_REPORT: &str = "layout_xor_report";
pub const MAX_RECEIPT_BYTES: u64 = 2 << 20;
const MAX_PATH_BYTES: usize = 4096;
const MAX_DIMENSION: u32 = 8192;
const MAX_TIME_MS: f64 = 86_400_000.0;
const MAX_XOR_SAMPLES: usize = 1_000;

/// A command for `steps` and its registry entry for `stdout_artifacts[step.id]`.
/// Include the entry's `max_bytes` in the manifest's aggregate stdout budget.
#[derive(Debug, Clone)]
pub struct LayoutManifestStep {
    pub step: Value,
    pub stdout_artifact: Value,
}

/// Render a pinned layout or an earlier step's workspace output to PNG.
#[derive(Debug, Clone)]
pub struct LayoutRenderSpec {
    pub id: String,
    /// `{files:<handle>}` or `{output}/<relative layout path>`.
    pub gds: String,
    /// Output-relative PNG path.
    pub png: String,
    pub preset: String,
    pub width: u32,
    pub timeout_s: u64,
}

impl LayoutRenderSpec {
    pub fn new(gds: impl Into<String>, png: impl Into<String>, preset: impl Into<String>) -> Self {
        Self {
            id: "layout_render".into(),
            gds: gds.into(),
            png: png.into(),
            preset: preset.into(),
            width: 3840,
            timeout_s: 180,
        }
    }

    pub fn build(&self) -> Result<LayoutManifestStep> {
        build_step(
            &self.id,
            vec![
                "render".into(),
                self.gds.clone(),
                "--out".into(),
                format!("{{output}}/{}", self.png),
                "--preset".into(),
                self.preset.clone(),
                "--width".into(),
                self.width.to_string(),
                "--json".into(),
            ],
            self.timeout_s,
        )
    }
}

/// Compare two layouts using exact integer DBU, with an optional visual diff.
#[derive(Debug, Clone)]
pub struct LayoutXorSpec {
    pub id: String,
    /// `{files:<handle>}` or `{output}/<relative layout path>`.
    pub a: String,
    /// `{files:<handle>}` or `{output}/<relative layout path>`.
    pub b: String,
    /// Output-relative PNG path.
    pub png: Option<String>,
    pub timeout_s: u64,
}

impl LayoutXorSpec {
    pub fn new(a: impl Into<String>, b: impl Into<String>) -> Self {
        Self {
            id: "layout_xor".into(),
            a: a.into(),
            b: b.into(),
            png: None,
            timeout_s: 180,
        }
    }

    pub fn build(&self) -> Result<LayoutManifestStep> {
        let mut args = vec![
            "diff".into(),
            self.a.clone(),
            self.b.clone(),
            "--exact-dbu".into(),
        ];
        if let Some(png) = &self.png {
            args.extend(["--out".into(), format!("{{output}}/{png}")]);
        }
        args.extend(["--fail-on-diff".into(), "--json".into()]);
        build_step(&self.id, args, self.timeout_s)
    }
}

fn build_step(id: &str, arguments: Vec<String>, timeout_s: u64) -> Result<LayoutManifestStep> {
    if !handle(id) || !(1..=86400).contains(&timeout_s) {
        return Err(Error::new(
            "STEP_INVALID",
            "invalid layout step handle or deadline",
        ));
    }
    let command = Command {
        tool: TOOL.into(),
        arguments,
        timeout_s,
        stdout_artifact: Some(id.into()),
    };
    let format = LayoutCommand::parse(&command)?
        .ok_or_else(|| Error::new("STEP_INVALID", "expected a RustLayout command"))?
        .report_format();
    Ok(LayoutManifestStep {
        step: json!({"id": id, "kind": "command", "tool": command.tool,
            "arguments": command.arguments, "timeout_s": timeout_s, "stdout_artifact": id}),
        stdout_artifact: json!({"path": format!("logs/{id}.stdout"), "format": format,
            "max_bytes": MAX_RECEIPT_BYTES}),
    })
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LayoutCommand<'a> {
    Render {
        gds: &'a str,
        png: &'a str,
        #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
        width: u32,
    },
    Xor {
        a: &'a str,
        b: &'a str,
        png: Option<&'a str>,
    },
}

fn workspace_relative(arg: &str) -> Option<&str> {
    let path = arg.strip_prefix("{output}/")?;
    (path.len() <= MAX_PATH_BYTES
        && !path.contains(['\0', '{', '}'])
        && relative_output(Path::new(path)))
    .then_some(path)
}

fn input_pin(arg: &str) -> Option<&str> {
    arg.strip_prefix("{files:")
        .and_then(|name| name.strip_suffix('}'))
        .filter(|name| handle(name))
}

fn layout_input(arg: &str) -> bool {
    input_pin(arg).is_some() || workspace_relative(arg).is_some()
}

fn png_output(arg: &str) -> bool {
    workspace_relative(arg).is_some_and(|path| path.ends_with(".png"))
}

impl<'a> LayoutCommand<'a> {
    /// Recognize the receipt-producing invocations. Other pinned commands use the
    /// ordinary diagnostic policy.
    pub(crate) fn parse(command: &'a Command) -> Result<Option<Self>> {
        if command.tool != TOOL
            || !matches!(
                command.arguments.first().map(String::as_str),
                Some("render" | "diff")
            )
        {
            return Ok(None);
        }
        let args: Vec<_> = command.arguments.iter().map(String::as_str).collect();
        let layout = match args.as_slice() {
            [
                "render",
                gds,
                "--out",
                png,
                "--preset",
                "auto" | "ihp-sg13g2" | "sky130a" | "gf180mcu-d",
                "--width",
                width,
                "--json",
            ] if layout_input(gds) && png_output(png) => width
                .parse::<u32>()
                .ok()
                .filter(|width| (1..=MAX_DIMENSION).contains(width))
                .map(|width| Self::Render { gds, png, width }),
            ["diff", a, b, "--exact-dbu", tail @ ..] if layout_input(a) && layout_input(b) => {
                match tail {
                    ["--fail-on-diff", "--json"] => Some(Self::Xor { a, b, png: None }),
                    ["--out", png, "--fail-on-diff", "--json"]
                    | ["--fail-on-diff", "--out", png, "--json"]
                    | ["--fail-on-diff", "--json", "--out", png]
                        if png_output(png) =>
                    {
                        Some(Self::Xor {
                            a,
                            b,
                            png: Some(png),
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        layout.map(Some).ok_or_else(|| {
            Error::new(
                "STEP_INVALID",
                "invalid RustLayout arguments for a layout render or exact XOR step",
            )
        })
    }

    pub(crate) fn report_format(self) -> &'static str {
        match self {
            Self::Render { .. } => RENDER_REPORT,
            Self::Xor { .. } => XOR_REPORT,
        }
    }

    pub(crate) fn file_pins(self) -> impl Iterator<Item = &'a str> {
        let (first, second) = match self {
            Self::Render { gds, .. } => (gds, None),
            Self::Xor { a, b, .. } => (a, Some(b)),
        };
        std::iter::once(first).chain(second).filter_map(input_pin)
    }

    pub(crate) fn png(self) -> Option<&'a str> {
        match self {
            Self::Render { png, .. } => Some(png),
            Self::Xor { png, .. } => png,
        }
    }

    pub(crate) fn png_relative(self) -> Option<&'a str> {
        self.png().and_then(workspace_relative)
    }
}

fn invalid_receipt(message: impl Into<String>) -> Error {
    Error::new("LAYOUT_RECEIPT_INVALID", message)
}

fn parse_receipt<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    if bytes.len() as u64 > MAX_RECEIPT_BYTES {
        return Err(invalid_receipt(
            "RustLayout receipt exceeds its byte budget",
        ));
    }
    serde_json::from_slice(bytes)
        .map_err(|error| invalid_receipt(format!("invalid RustLayout receipt: {error}")))
}

fn valid_text(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.len() <= limit && !value.contains('\0')
}

fn valid_time(value: f64) -> bool {
    (0.0..=MAX_TIME_MS).contains(&value)
}

fn valid_dimensions(width: u32, height: u32) -> bool {
    (1..=MAX_DIMENSION).contains(&width) && (1..=MAX_DIMENSION).contains(&height)
}

/// Verified fields of a RustLayout render receipt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayoutRenderReceipt {
    pub file: String,
    pub out: String,
    pub adapter: String,
    pub backend: String,
    pub width: u32,
    pub height: u32,
    pub bbox_dbu: [i64; 4],
    pub load_ms: f64,
    pub render_ms: f64,
    pub total_ms: f64,
}

#[derive(Deserialize)]
struct Timings {
    total_ms: f64,
}

#[derive(Deserialize)]
struct RenderStats {
    timings: Timings,
}

/// Parse the `rusteda.v1` report emitted by `rustlayout render --json`.
pub fn parse_layout_render_receipt(bytes: &[u8]) -> Result<LayoutRenderReceipt> {
    #[derive(Deserialize)]
    struct Receipt {
        schema: String,
        file: String,
        out: String,
        adapter: String,
        backend: String,
        width: u32,
        height: u32,
        bbox_dbu: [i64; 4],
        load_ms: f64,
        render_stats: RenderStats,
        total_ms: f64,
    }
    let receipt: Receipt = parse_receipt(bytes)?;
    let render_ms = receipt.render_stats.timings.total_ms;
    let [x0, y0, x1, y1] = receipt.bbox_dbu;
    if receipt.schema != "rusteda.v1"
        || !valid_text(&receipt.file, MAX_PATH_BYTES)
        || !valid_text(&receipt.out, MAX_PATH_BYTES)
        || !valid_text(&receipt.adapter, 1024)
        || !valid_text(&receipt.backend, 1024)
        || !valid_dimensions(receipt.width, receipt.height)
        || x0 > x1
        || y0 > y1
        || !valid_time(receipt.load_ms)
        || !valid_time(render_ms)
        || !valid_time(receipt.total_ms)
        || receipt.load_ms > receipt.total_ms
        || render_ms > receipt.total_ms
    {
        return Err(invalid_receipt(
            "invalid RustLayout render schema, dimensions, bounds or timings",
        ));
    }
    Ok(LayoutRenderReceipt {
        file: receipt.file,
        out: receipt.out,
        adapter: receipt.adapter,
        backend: receipt.backend,
        width: receipt.width,
        height: receipt.height,
        bbox_dbu: receipt.bbox_dbu,
        load_ms: receipt.load_ms,
        render_ms,
        total_ms: receipt.total_ms,
    })
}

/// A positive fractional DBU² remainder, represented exactly by RustLayout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct LayoutXorFraction {
    pub numerator: String,
    pub denominator: String,
}

impl LayoutXorFraction {
    fn valid(&self) -> bool {
        let digits =
            |s: &str| !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
        digits(&self.numerator)
            && digits(&self.denominator)
            && (self.numerator.len(), &self.numerator) < (self.denominator.len(), &self.denominator)
    }
}

/// The exact verdict and aggregate counts. Layer details and sample boxes remain in the
/// original stdout artifact.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayoutXorReceipt {
    pub a: String,
    pub b: String,
    pub identical: bool,
    pub total_diff_boxes: u64,
    pub total_diff_area_dbu2: u128,
    pub total_diff_area_fraction_dbu2: Option<LayoutXorFraction>,
    pub layers_checked: u64,
    pub tiles_checked: u64,
    pub tiles_pruned_identical: u64,
    pub truncated: bool,
    pub exact_elapsed_ms: f64,
    pub visual: Option<LayoutXorImage>,
}

/// The optional visual preview accompanying an exact XOR receipt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayoutXorImage {
    pub out: String,
    pub width: u32,
    pub height: u32,
    pub diff_pixels: u64,
    pub render_ms: f64,
}

#[derive(Deserialize)]
struct LayerSummary {
    diff_boxes: u64,
    bbox_dbu: [i64; 4],
}

#[derive(Deserialize)]
struct DiffBox {
    layer: u16,
    datatype: u16,
    bbox_dbu: [i64; 4],
}

#[derive(Deserialize)]
struct ExactDiff {
    status: String,
    identical: bool,
    total_diff_boxes: u64,
    total_diff_area_dbu2: u128,
    total_diff_area_fraction_dbu2: Option<LayoutXorFraction>,
    layers_checked: u64,
    diff_layers: BTreeMap<String, LayerSummary>,
    diffs: Vec<DiffBox>,
    truncated: bool,
    tiles_checked: u64,
    tiles_pruned_identical: u64,
}

fn nonempty_box(bounds: [i64; 4]) -> bool {
    let [x0, y0, x1, y1] = bounds;
    x0 < x1 && y0 < y1
}

impl ExactDiff {
    fn valid(&self) -> bool {
        let areas_are_positive =
            self.total_diff_area_dbu2 > 0 || self.total_diff_area_fraction_dbu2.is_some();
        let layers = self.diff_layers.values().try_fold(0_u64, |sum, layer| {
            if layer.diff_boxes == 0 || !nonempty_box(layer.bbox_dbu) {
                return None;
            }
            sum.checked_add(layer.diff_boxes)
        });
        self.status == "verified"
            && self.identical == (self.total_diff_boxes == 0)
            && self.identical != areas_are_positive
            && self
                .total_diff_area_fraction_dbu2
                .as_ref()
                .is_none_or(LayoutXorFraction::valid)
            && self.diff_layers.len() as u64 <= self.layers_checked
            && self.layers_checked <= 1 << 32
            && layers == Some(self.total_diff_boxes)
            && self.diffs.len() <= MAX_XOR_SAMPLES
            && self.diffs.len() as u64 <= self.total_diff_boxes
            && self.truncated == (self.total_diff_boxes > self.diffs.len() as u64)
            && self.tiles_pruned_identical <= self.tiles_checked
            && self.diffs.iter().all(|sample| {
                let key = format!("{}/{}", sample.layer, sample.datatype);
                nonempty_box(sample.bbox_dbu) && self.diff_layers.contains_key(&key)
            })
    }
}

#[derive(Deserialize)]
struct VisualDiff {
    out: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    diff_pixels: Option<u64>,
    total_pixels: Option<u64>,
    diff_percent: Option<f64>,
    render_stats: Option<RenderStats>,
}

impl VisualDiff {
    fn validate(self) -> Result<Option<LayoutXorImage>> {
        match (
            self.out,
            self.width,
            self.height,
            self.diff_pixels,
            self.total_pixels,
            self.diff_percent,
            self.render_stats,
        ) {
            (None, None, None, None, None, None, None) => Ok(None),
            (
                Some(out),
                Some(width),
                Some(height),
                Some(diff_pixels),
                Some(total),
                Some(percent),
                Some(stats),
            ) if valid_text(&out, MAX_PATH_BYTES)
                && valid_dimensions(width, height)
                && total == u64::from(width) * u64::from(height)
                && diff_pixels <= total
                && (0.0..=100.0).contains(&percent)
                && valid_time(stats.timings.total_ms) =>
            {
                Ok(Some(LayoutXorImage {
                    out,
                    width,
                    height,
                    diff_pixels,
                    render_ms: stats.timings.total_ms,
                }))
            }
            _ => Err(invalid_receipt(
                "invalid RustLayout exact XOR visual report",
            )),
        }
    }
}

/// Parse a complete `rusteda.v1` exact XOR receipt. A well-formed difference is returned
/// as a verdict with `identical = false` even if RustLayout exited with `--fail-on-diff`.
pub fn parse_layout_xor_receipt(bytes: &[u8]) -> Result<LayoutXorReceipt> {
    #[derive(Deserialize)]
    struct Receipt {
        schema: String,
        a: String,
        b: String,
        exact_dbu: ExactDiff,
        exact_elapsed_ms: f64,
        render_error: Option<String>,
        #[serde(flatten)]
        visual: VisualDiff,
    }
    let receipt: Receipt = parse_receipt(bytes)?;
    let exact = receipt.exact_dbu;
    if receipt.schema != "rusteda.v1"
        || !valid_text(&receipt.a, MAX_PATH_BYTES)
        || !valid_text(&receipt.b, MAX_PATH_BYTES)
        || !valid_time(receipt.exact_elapsed_ms)
        || receipt.render_error.is_some()
        || !exact.valid()
    {
        return Err(invalid_receipt(
            "invalid RustLayout exact XOR schema or inconsistent counts",
        ));
    }
    Ok(LayoutXorReceipt {
        a: receipt.a,
        b: receipt.b,
        identical: exact.identical,
        total_diff_boxes: exact.total_diff_boxes,
        total_diff_area_dbu2: exact.total_diff_area_dbu2,
        total_diff_area_fraction_dbu2: exact.total_diff_area_fraction_dbu2,
        layers_checked: exact.layers_checked,
        tiles_checked: exact.tiles_checked,
        tiles_pruned_identical: exact.tiles_pruned_identical,
        truncated: exact.truncated,
        exact_elapsed_ms: receipt.exact_elapsed_ms,
        visual: receipt.visual.validate()?,
    })
}

#[cfg(target_os = "linux")]
pub(crate) mod execution {
    use super::*;
    use crate::exec::template::Context;
    use std::{fs, io::Read};

    #[derive(Debug, Serialize)]
    #[serde(untagged)]
    pub(crate) enum Verification {
        Render(LayoutRenderReceipt),
        Xor(LayoutXorReceipt),
    }

    impl LayoutCommand<'_> {
        pub(crate) fn verify(
            self,
            context: &Context,
            stdout: &Path,
            max_bytes: u64,
        ) -> Result<Verification> {
            let bytes = read_report(stdout, max_bytes.min(MAX_RECEIPT_BYTES))?;
            match self {
                Self::Render { gds, png, width } => {
                    let report = parse_layout_render_receipt(&bytes)?;
                    if report.file != context.expand(gds)?
                        || report.out != context.expand(png)?
                        || report.width != width
                    {
                        return Err(invalid_receipt(
                            "RustLayout render receipt differs from its command",
                        ));
                    }
                    let path = context
                        .output_path(workspace_relative(png).expect("validated PNG path"))?;
                    check_png(&path, (report.width, report.height))?;
                    Ok(Verification::Render(report))
                }
                Self::Xor { a, b, png } => {
                    let report = parse_layout_xor_receipt(&bytes)?;
                    let out = png.map(|arg| context.expand(arg)).transpose()?;
                    if report.a != context.expand(a)?
                        || report.b != context.expand(b)?
                        || report.visual.as_ref().map(|visual| visual.out.as_str())
                            != out.as_deref()
                    {
                        return Err(invalid_receipt(
                            "RustLayout exact XOR receipt differs from its command",
                        ));
                    }
                    if let Some((path, visual)) = self.png_relative().zip(report.visual.as_ref()) {
                        check_png(&context.output_path(path)?, (visual.width, visual.height))?;
                    }
                    Ok(Verification::Xor(report))
                }
            }
        }
    }

    fn read_report(path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.len() > max_bytes {
            return Err(invalid_receipt(
                "RustLayout receipt must be a regular file within its byte budget",
            ));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(max_bytes + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(invalid_receipt(
                "RustLayout receipt exceeds its byte budget",
            ));
        }
        Ok(bytes)
    }

    fn check_png(path: &Path, dimensions: (u32, u32)) -> Result<()> {
        let invalid = || {
            Error::new(
                "LAYOUT_OUTPUT_INVALID",
                format!("invalid or missing PNG: {}", path.display()),
            )
        };
        if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
            return Err(invalid());
        }
        let mut header = [0; 24];
        fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .map_err(|_| invalid())?;
        if &header[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
            return Err(invalid());
        }
        let width = u32::from_be_bytes(header[16..20].try_into().expect("four PNG width bytes"));
        let height = u32::from_be_bytes(header[20..24].try_into().expect("four PNG height bytes"));
        if dimensions != (width, height) {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render() -> Value {
        json!({
            "schema": "rusteda.v1",
            "file": "chip.gds",
            "out": "chip.png",
            "adapter": "Test GPU",
            "backend": "Vulkan",
            "width": 3840,
            "height": 1920,
            "bbox_dbu": [-10, -20, 200, 300],
            "load_ms": 0.25,
            "render_stats": {"timings": {"total_ms": 1.5}, "draw_calls": 1},
            "total_ms": 2.0
        })
    }

    fn xor() -> Value {
        json!({
            "schema": "rusteda.v1",
            "a": "before.gds",
            "b": "after.gds",
            "exact_elapsed_ms": 0.1,
            "exact_dbu": {
                "status": "verified",
                "identical": true,
                "total_diff_boxes": 0,
                "total_diff_area_dbu2": 0,
                "layers_checked": 2,
                "diff_layers": {},
                "diffs": [],
                "truncated": false,
                "tiles_checked": 3,
                "tiles_pruned_identical": 3
            }
        })
    }

    fn planted_xor() -> Value {
        let mut receipt = xor();
        let exact = &mut receipt["exact_dbu"];
        exact["identical"] = json!(false);
        exact["total_diff_boxes"] = json!(1);
        exact["total_diff_area_dbu2"] = json!(1);
        exact["diff_layers"] = json!({"68/20": {"diff_boxes": 1, "bbox_dbu": [2, 2, 3, 3]}});
        exact["diffs"] = json!([{"layer": 68, "datatype": 20, "bbox_dbu": [2, 2, 3, 3]}]);
        exact["tiles_pruned_identical"] = json!(2);
        receipt
    }

    #[test]
    fn render_receipt_reports_dimensions_and_nested_timing() {
        let receipt = parse_layout_render_receipt(render().to_string().as_bytes()).unwrap();
        assert_eq!((receipt.width, receipt.height), (3840, 1920));
        assert_eq!(receipt.bbox_dbu, [-10, -20, 200, 300]);
        assert_eq!(
            (receipt.load_ms, receipt.render_ms, receipt.total_ms),
            (0.25, 1.5, 2.0)
        );
    }

    #[test]
    fn exact_xor_receipt_distinguishes_a_match_from_a_planted_dbu_difference() {
        let clean = parse_layout_xor_receipt(xor().to_string().as_bytes()).unwrap();
        assert!(clean.identical);
        assert_eq!(clean.total_diff_boxes, 0);
        let planted = parse_layout_xor_receipt(planted_xor().to_string().as_bytes()).unwrap();
        assert!(!planted.identical);
        assert_eq!(
            (planted.total_diff_boxes, planted.total_diff_area_dbu2),
            (1, 1)
        );
    }

    #[test]
    fn exact_xor_receipt_keeps_fractional_area_and_truncated_sample_counts() {
        let mut receipt = planted_xor();
        let exact = &mut receipt["exact_dbu"];
        exact["total_diff_area_dbu2"] = json!(0);
        exact["total_diff_area_fraction_dbu2"] = json!({"numerator":"1", "denominator":"2"});
        exact["diffs"] = json!([]);
        exact["truncated"] = json!(true);
        let report = parse_layout_xor_receipt(receipt.to_string().as_bytes()).unwrap();
        assert_eq!(
            report.total_diff_area_fraction_dbu2.unwrap().denominator,
            "2"
        );
        assert!(report.truncated);
    }

    #[test]
    fn receipts_reject_malformed_truncated_and_oversized_json() {
        for checked in [
            render().to_string(),
            xor().to_string(),
            planted_xor().to_string(),
        ] {
            let truncated = &checked.as_bytes()[..checked.len() - 1];
            assert!(parse_layout_render_receipt(truncated).is_err());
            assert!(parse_layout_xor_receipt(truncated).is_err());
        }
        let oversized = vec![b' '; MAX_RECEIPT_BYTES as usize + 1];
        for bytes in [b"".as_slice(), b"{}", b"{broken", oversized.as_slice()] {
            assert_eq!(
                parse_layout_render_receipt(bytes).unwrap_err().code,
                "LAYOUT_RECEIPT_INVALID"
            );
            assert_eq!(
                parse_layout_xor_receipt(bytes).unwrap_err().code,
                "LAYOUT_RECEIPT_INVALID"
            );
        }
    }

    #[test]
    fn render_receipt_requires_well_formed_fields_and_bounded_values() {
        for (field, invalid) in [
            ("/schema", json!("rusteda.v2")),
            ("/file", json!("")),
            ("/width", json!("3840")),
            ("/height", json!(8193)),
            ("/bbox_dbu", json!([1, 1, 0, 0])),
            ("/load_ms", json!(-0.1)),
            ("/render_stats/timings/total_ms", json!(null)),
            ("/total_ms", json!(0.1)),
        ] {
            let mut receipt = render();
            *receipt.pointer_mut(field).unwrap() = invalid;
            assert!(
                parse_layout_render_receipt(receipt.to_string().as_bytes()).is_err(),
                "{field}"
            );
        }
        let mut missing = render();
        missing.as_object_mut().unwrap().remove("render_stats");
        assert!(parse_layout_render_receipt(missing.to_string().as_bytes()).is_err());
        let duplicate = render()
            .to_string()
            .replace("\"width\":3840", "\"width\":3840,\"width\":1");
        assert!(parse_layout_render_receipt(duplicate.as_bytes()).is_err());
    }

    #[test]
    fn exact_xor_receipt_rejects_visual_only_reports_and_inconsistent_verdicts() {
        for (field, invalid) in [
            ("/exact_dbu/status", json!("unverified")),
            ("/exact_elapsed_ms", json!(-1)),
            ("/exact_dbu/identical", json!(true)),
            ("/exact_dbu/total_diff_boxes", json!(-1)),
            ("/exact_dbu/total_diff_area_dbu2", json!(0)),
            ("/exact_dbu/diff_layers/68~120/diff_boxes", json!(2)),
            ("/exact_dbu/diffs/0/bbox_dbu", json!([3, 3, 2, 2])),
            ("/exact_dbu/tiles_pruned_identical", json!(4)),
            ("/exact_dbu/truncated", json!(true)),
        ] {
            let mut receipt = planted_xor();
            *receipt.pointer_mut(field).unwrap() = invalid;
            assert!(
                parse_layout_xor_receipt(receipt.to_string().as_bytes()).is_err(),
                "{field}"
            );
        }
        let mut visual = xor();
        visual.as_object_mut().unwrap().remove("exact_dbu");
        visual["diff_pixels"] = json!(0);
        assert!(parse_layout_xor_receipt(visual.to_string().as_bytes()).is_err());
        let mut missing = xor();
        missing["exact_dbu"]
            .as_object_mut()
            .unwrap()
            .remove("identical");
        assert!(parse_layout_xor_receipt(missing.to_string().as_bytes()).is_err());
        let duplicate = xor().to_string().replace(
            "\"identical\":true",
            "\"identical\":false,\"identical\":true",
        );
        assert!(parse_layout_xor_receipt(duplicate.as_bytes()).is_err());
    }

    #[test]
    fn exact_xor_receipt_checks_the_optional_visual_report() {
        let mut receipt = xor();
        receipt.as_object_mut().unwrap().extend(
            json!({
                "out": "diff.png",
                "width": 64,
                "height": 32,
                "diff_pixels": 0,
                "total_pixels": 2048,
                "diff_percent": 0.0,
                "render_stats": {"timings": {"total_ms": 1.5}}
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        let visual = parse_layout_xor_receipt(receipt.to_string().as_bytes())
            .unwrap()
            .visual
            .unwrap();
        assert_eq!(
            (visual.width, visual.height, visual.render_ms),
            (64, 32, 1.5)
        );

        receipt["total_pixels"] = json!(1);
        assert!(parse_layout_xor_receipt(receipt.to_string().as_bytes()).is_err());
        receipt["total_pixels"] = json!(2048);
        receipt.as_object_mut().unwrap().remove("out");
        assert!(parse_layout_xor_receipt(receipt.to_string().as_bytes()).is_err());
    }
}
