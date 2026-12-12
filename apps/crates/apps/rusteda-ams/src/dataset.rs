// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Streaming analog SPICE `.raw` writer and `rusteda.mixed-dataset.v1` serialization with
//! deterministic cryptographic event digests.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use rusteda_ams_contract::canonical_sha256;
use rustspice_core::SimResult;
use rustspice_solver::TranSink;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bridges::{BridgeDiagnostic, BridgeEvent};
use crate::config::AmsError;

pub const MIXED_DATASET_SCHEMA: &str = "rusteda.mixed-dataset.v1";

/// Captures accepted transient rows from `TransientSession` strictly post-acceptance into a
/// single contiguous flat buffer (zero per-step heap allocations).
#[derive(Clone, Debug, Default)]
pub struct AnalogRecorder {
    pub times_s: Vec<f64>,
    pub row_width: usize,
    pub flat_values: Vec<f64>,
}

impl AnalogRecorder {
    /// Pre-allocate contiguous storage for an estimated transient row count and MNA width.
    pub fn with_capacity(rows: usize, row_width: usize) -> Self {
        let cap_rows = rows.min(512_000);
        Self {
            times_s: Vec::with_capacity(cap_rows),
            row_width,
            flat_values: Vec::with_capacity(cap_rows.saturating_mul(row_width)),
        }
    }

    /// Number of recorded accepted transient rows.
    #[inline]
    pub fn len(&self) -> usize {
        self.times_s.len()
    }

    /// True if no rows have been recorded yet.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.times_s.is_empty()
    }

    /// Borrow row `idx` as a contiguous slice of MNA unknowns.
    #[inline]
    pub fn row(&self, idx: usize) -> Option<&[f64]> {
        if self.row_width == 0 || idx >= self.times_s.len() {
            return None;
        }
        let start = idx * self.row_width;
        self.flat_values.get(start..start + self.row_width)
    }
}

impl TranSink for AnalogRecorder {
    fn row(&mut self, t: f64, x: &[f64]) -> SimResult<()> {
        if self.times_s.is_empty() {
            self.row_width = x.len();
        }
        self.times_s.push(t);
        self.flat_values.extend_from_slice(x);
        Ok(())
    }
}

/// Digital signal trace stored as deduplicated `(time_fs, value_binary)` transitions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigitalTraceDoc {
    pub name: String,
    pub width: usize,
    pub left: i64,
    pub right: i64,
    pub signed: bool,
    pub transitions: Vec<(u64, String)>,
}

/// Quantitative solver and scheduler counters (Phase 4 & Phase 9 campaign metrics).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoSimStats {
    pub accepted_steps: usize,
    pub rejected_steps: usize,
    pub nr_iterations: usize,
    pub lu_factorizations: usize,
    pub crossing_refinements: u64,
    pub crossing_count: u64,
    pub digital_events: u64,
    pub bridge_transitions: u64,
    pub analog_rows: usize,
    pub delta_cycles_max: u32,
}

/// Canonical mixed-signal output receipt (`rusteda.mixed-dataset.v1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixedDatasetDoc {
    pub schema: String,
    pub name: String,
    pub stop_time_fs: u64,
    pub analog_raw: Option<String>,
    pub vcd: Option<String>,
    pub analog_nodes: Vec<String>,
    pub digital_signals: BTreeMap<String, DigitalTraceDoc>,
    pub bridge_events: Vec<BridgeEvent>,
    pub diagnostics: Vec<BridgeDiagnostic>,
    pub stats: CoSimStats,
    /// Deterministic SHA-256 over analog rows + digital transitions + bridge events + diagnostics.
    pub digest_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_ms: Option<f64>,
}

impl MixedDatasetDoc {
    /// Compute deterministic digest across analog samples, digital transitions, bridge events,
    /// and diagnostics (excluding wall-clock timing).
    pub fn compute_digest(
        analog_times: &[f64],
        analog_flat_values: &[f64],
        row_width: usize,
        digital_signals: &BTreeMap<String, DigitalTraceDoc>,
        bridge_events: &[BridgeEvent],
        diagnostics: &[BridgeDiagnostic],
    ) -> String {
        let mut h = Sha256::new();
        h.update(b"rusteda.mixed-dataset.v1\n");
        h.update((analog_times.len() as u64).to_le_bytes());
        let mut chunk = Vec::with_capacity(64 * 1024);
        if row_width > 0 {
            for (&t, row) in analog_times
                .iter()
                .zip(analog_flat_values.chunks_exact(row_width))
            {
                chunk.extend_from_slice(&canonical_f64_bits(t).to_le_bytes());
                chunk.extend_from_slice(&(row.len() as u64).to_le_bytes());
                for &v in row {
                    chunk.extend_from_slice(&canonical_f64_bits(v).to_le_bytes());
                }
                if chunk.len() >= 60 * 1024 {
                    h.update(&chunk);
                    chunk.clear();
                }
            }
        }
        if !chunk.is_empty() {
            h.update(&chunk);
        }
        let digital_hash = canonical_sha256(digital_signals)
            .expect("digital trace map serializes deterministically");
        h.update(digital_hash.as_bytes());
        let events_hash =
            canonical_sha256(&bridge_events).expect("bridge events serialize deterministically");
        h.update(events_hash.as_bytes());
        let diag_hash =
            canonical_sha256(&diagnostics).expect("diagnostics serialize deterministically");
        h.update(diag_hash.as_bytes());
        format!("sha256:{:x}", h.finalize())
    }

    /// Write compact canonical JSON to `path`.
    pub fn write_json(&self, path: &Path) -> Result<(), AmsError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| {
                AmsError::io(format!(
                    "cannot create directory `{}`: {e}",
                    parent.display()
                ))
            })?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| AmsError::io(format!("serialize mixed dataset: {e}")))?;
        fs::write(path, bytes)
            .map_err(|e| AmsError::io(format!("write `{}`: {e}", path.display())))?;
        Ok(())
    }
}

#[inline]
fn canonical_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

/// Write an ngspice / `RustSchem`-compatible binary SPICE `.raw` file containing `time`,
/// all non-ground node voltages `v(<node>)`, and independent voltage source currents `i(<vsrc>)`.
pub fn write_binary_raw(
    path: &Path,
    title: &str,
    node_names: &[String],
    vsrc_names: &[String],
    vsrc_branch_idx: &[usize],
    times_s: &[f64],
    flat_values: &[f64],
    row_width: usize,
) -> Result<(), AmsError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            AmsError::io(format!(
                "cannot create directory `{}`: {e}",
                parent.display()
            ))
        })?;
    }
    let file = File::create(path)
        .map_err(|e| AmsError::io(format!("create rawfile `{}`: {e}", path.display())))?;
    let mut w = BufWriter::with_capacity(128 << 10, file);

    // Variable 0 is always `time`; followed by 1-based node voltages, then voltage-source currents.
    let n_nodes = node_names.len().saturating_sub(1);
    let n_vsrcs = vsrc_names.len().min(vsrc_branch_idx.len());
    let n_vars = 1 + n_nodes + n_vsrcs;
    let avail_rows = flat_values.len().checked_div(row_width).unwrap_or(0);
    let n_points = times_s.len().min(avail_rows);

    let map_io =
        |e: std::io::Error| AmsError::io(format!("write rawfile `{}`: {e}", path.display()));
    writeln!(w, "Title: {title}").map_err(map_io)?;
    writeln!(w, "Date: deterministic").map_err(map_io)?;
    writeln!(w, "Plotname: Transient Analysis").map_err(map_io)?;
    writeln!(w, "Flags: real").map_err(map_io)?;
    writeln!(w, "No. Variables: {n_vars}").map_err(map_io)?;
    writeln!(w, "No. Points: {n_points}").map_err(map_io)?;
    writeln!(w, "Variables:").map_err(map_io)?;
    writeln!(w, "\t0\ttime\ttime").map_err(map_io)?;
    for (idx, name) in node_names.iter().enumerate().skip(1) {
        let lower = name.to_ascii_lowercase();
        writeln!(w, "\t{idx}\tv({lower})\tvoltage").map_err(map_io)?;
    }
    for (k, name) in vsrc_names.iter().take(n_vsrcs).enumerate() {
        let var_idx = 1 + n_nodes + k;
        let lower = name.to_ascii_lowercase();
        writeln!(w, "\t{var_idx}\ti({lower})\tcurrent").map_err(map_io)?;
    }
    writeln!(w, "Binary:").map_err(map_io)?;

    if row_width > 0 {
        for (&t, row) in times_s
            .iter()
            .zip(flat_values.chunks_exact(row_width))
            .take(n_points)
        {
            w.write_all(&t.to_le_bytes()).map_err(map_io)?;
            for node_idx in 0..n_nodes {
                let val = row.get(node_idx).copied().unwrap_or(0.0);
                w.write_all(&val.to_le_bytes()).map_err(map_io)?;
            }
            for &br_idx in vsrc_branch_idx.iter().take(n_vsrcs) {
                let val = row.get(br_idx).copied().unwrap_or(0.0);
                w.write_all(&val.to_le_bytes()).map_err(map_io)?;
            }
        }
    }
    w.flush().map_err(map_io)?;
    Ok(())
}
