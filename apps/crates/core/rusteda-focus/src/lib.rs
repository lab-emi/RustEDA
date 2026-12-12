// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Single-slot semantic focus exchange. Readers never wait for the writer lock.
#![deny(unsafe_code)]

use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const FOCUS_SCHEMA: &str = "rusteda.focus.v1";
const MAX_BYTES: u64 = 1 << 20;

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let schema = String::deserialize(de)?;
    if schema != FOCUS_SCHEMA {
        return Err(serde::de::Error::custom("expected rusteda.focus.v1"));
    }
    Ok(schema)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusMessage {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub origin: String,
    pub seq: u64,
    pub targets: Vec<FocusTarget>,
    pub hint: Option<FocusHint>,
    pub layers: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusTarget {
    pub kind: FocusTargetKind,
    pub block: String,
    pub path: Option<String>,
    pub uid: Option<String>,
    pub net: Option<String>,
    pub bit: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusTargetKind {
    Instance,
    Net,
    Pin,
    #[serde(rename = "drc", alias = "drc_marker")]
    DrcMarker,
    #[serde(rename = "lvs", alias = "lvs_mismatch")]
    LvsMismatch,
    TimingPath,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusHint {
    pub space: String,
    pub bbox_units: [i64; 4],
}

#[derive(Debug, Deserialize)]
struct Legacy {
    origin: Option<String>,
    seq: Option<u64>,
    bbox_dbu: Option<[i64; 4]>,
    #[serde(default)]
    layers: Vec<String>,
}

#[derive(Debug)]
pub struct FocusChannel {
    path: PathBuf,
    origin: String,
    last_seen_seq: u64,
    legacy_bytes: Option<Vec<u8>>,
}

impl FocusChannel {
    pub fn new(path: impl Into<PathBuf>, origin: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            origin: origin.into(),
            last_seen_seq: 0,
            legacy_bytes: None,
        }
    }

    /// Assign a project-wide sequence even when several tools publish concurrently.
    /// The lock must live on a separate inode because publication replaces the file.
    pub fn write(
        &mut self,
        targets: Vec<FocusTarget>,
        hint: Option<FocusHint>,
        layers: Vec<String>,
    ) -> io::Result<FocusMessage> {
        let dir = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        fs::create_dir_all(&dir)?;
        let mut lock_path = self.path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        lock.lock()?;
        let current = self.read()?.map_or(0, |msg| msg.seq);
        let seq = next(current.max(self.last_seen_seq))?;
        let msg = FocusMessage {
            schema: FOCUS_SCHEMA.into(),
            origin: self.origin.clone(),
            seq,
            targets,
            hint,
            layers,
        };
        let bytes = serde_json::to_vec(&msg).map_err(invalid)?;
        check_size(&bytes)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|e| e.error)?;
        self.last_seen_seq = seq;
        self.legacy_bytes = None;
        Ok(msg)
    }

    pub fn poll(&mut self) -> io::Result<Option<FocusMessage>> {
        let Some(msg) = self.read()? else {
            return Ok(None);
        };
        if msg.seq <= self.last_seen_seq {
            return Ok(None);
        }
        self.last_seen_seq = msg.seq;
        Ok((msg.origin != self.origin).then_some(msg))
    }

    fn read(&mut self) -> io::Result<Option<FocusMessage>> {
        let file = match File::open(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        check_size(&bytes)?;
        #[derive(Deserialize)]
        struct Header {
            schema: String,
        }
        let header: Header = serde_json::from_slice(&bytes).map_err(invalid)?;
        if header.schema != "rustlayout.focus.v1" {
            let msg = serde_json::from_slice(&bytes).map_err(invalid)?;
            self.legacy_bytes = None;
            return Ok(Some(msg));
        }
        let legacy: Legacy = serde_json::from_slice(&bytes).map_err(invalid)?;
        let seq = match legacy.seq {
            Some(seq) => seq,
            None if self.legacy_bytes.as_ref() == Some(&bytes) => return Ok(None),
            None => next(self.last_seen_seq)?,
        };
        self.legacy_bytes = Some(bytes);
        Ok(Some(FocusMessage {
            schema: FOCUS_SCHEMA.into(),
            // The legacy schema names the receiver. Its writer may be another tool.
            origin: legacy.origin.unwrap_or_else(|| "legacy:rustlayout".into()),
            seq,
            targets: vec![],
            hint: legacy.bbox_dbu.map(|bbox_units| FocusHint {
                space: "layout:dbu".into(),
                bbox_units,
            }),
            layers: legacy.layers,
        }))
    }
}

fn next(seq: u64) -> io::Result<u64> {
    seq.checked_add(1)
        .ok_or_else(|| io::Error::other("focus sequence exhausted"))
}

fn invalid(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "focus message exceeds 1 MiB",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
