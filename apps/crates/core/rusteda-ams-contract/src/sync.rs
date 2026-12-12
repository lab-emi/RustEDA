// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

pub const SYNC_SCHEMA: &str = "rusteda.sync.v1";
const MAX_BYTES: u64 = 16 << 20;

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::schema(de, SYNC_SCHEMA)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncLockDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub sync_rev: u64,
    pub parent_sync_rev: Option<u64>,
    pub blocks: BTreeMap<String, BlockSyncState>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockSyncState {
    pub schem: Option<SchemSync>,
    pub rtl: Option<RtlSync>,
    pub layout: Option<LayoutSync>,
    #[serde(rename = "abstract")]
    pub abstract_ref: Option<AbstractSync>,
    pub pnr: Option<PnrSync>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub stale: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemSync {
    pub path: String,
    pub elec_rev: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RtlSync {
    pub path: String,
    pub rtl_sources_sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutSync {
    pub path: String,
    pub layout_rev: String,
    pub synced_elec_rev: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbstractSync {
    pub path: String,
    pub interface_rev: String,
    pub body_rev: String,
    /// Snapshot for display only. Signoff always derives the live tier from the manifest.
    pub tier: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PnrSync {
    pub workspace: String,
    pub consumed_interface_rev: Option<String>,
    pub consumed_body_rev: Option<String>,
    pub pnr_rev: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncEdgeStatus {
    InSync,
    Behind,
    Conflict,
    Absent,
}

impl SyncEdgeStatus {
    /// Compare two revisions of the same data against the last common revision.
    /// Two unequal heads with no common history are conservatively a conflict.
    pub fn compare(source: Option<&str>, target: Option<&str>, base: Option<&str>) -> Self {
        match (source, target) {
            (Some(a), Some(b)) if a == b => Self::InSync,
            (Some(a), Some(b)) if base == Some(a) || base == Some(b) => Self::Behind,
            (Some(_), Some(_)) => Self::Conflict,
            _ => Self::Absent,
        }
    }

    fn consumed(source: Option<&str>, consumed: Option<&str>) -> Self {
        Self::compare(source, consumed, consumed)
    }
}

impl BlockSyncState {
    pub fn schematic_to_layout(&self) -> SyncEdgeStatus {
        SyncEdgeStatus::consumed(
            self.schem.as_ref().map(|s| s.elec_rev.as_str()),
            self.layout
                .as_ref()
                .and_then(|l| l.synced_elec_rev.as_deref()),
        )
    }

    pub fn interface_to_pnr(&self) -> SyncEdgeStatus {
        SyncEdgeStatus::consumed(
            self.abstract_ref.as_ref().map(|a| a.interface_rev.as_str()),
            self.pnr
                .as_ref()
                .and_then(|p| p.consumed_interface_rev.as_deref()),
        )
    }

    pub fn body_to_pnr(&self) -> SyncEdgeStatus {
        SyncEdgeStatus::consumed(
            self.abstract_ref.as_ref().map(|a| a.body_rev.as_str()),
            self.pnr
                .as_ref()
                .and_then(|p| p.consumed_body_rev.as_deref()),
        )
    }
}

impl SyncLockDoc {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        check_size(&bytes)?;
        serde_json::from_slice(&bytes).map_err(invalid)
    }

    pub fn write_atomic(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let bytes = super::canonical_json(self).map_err(invalid)?;
        check_size(&bytes)?;
        std::fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| e.error)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync ledger exceeds 16 MiB",
        ));
    }
    Ok(())
}

fn invalid(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
