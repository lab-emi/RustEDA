// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    design::{ResourceLimits, read_bytes},
    error::{Error, Result},
    workspace,
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

static WRITE_ID: AtomicU64 = AtomicU64::new(0);
const OWNER: &[u8] = b"rusteda.design.v1\n";

pub(super) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn key(value: impl Serialize) -> Result<String> {
    Ok(sha(&serde_json::to_vec(&value)?))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub sha256: String,
    pub bytes: u64,
    pub directory: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct FileStamp {
    bytes: u64,
    modified: SystemTime,
    #[cfg(unix)]
    device_and_inode: (u64, u64),
}

impl FileStamp {
    pub(super) fn for_path(path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            bytes: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            device_and_inode: (metadata.dev(), metadata.ino()),
        })
    }

    pub fn pin(path: &Path, bounds: &ResourceLimits) -> Result<(Identity, Self)> {
        let stamp = Self::for_path(path)?;
        let identity = Identity::file(path, bounds)?;
        stamp.verify(path)?;
        Ok((identity, stamp))
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        if Self::for_path(path).as_ref().ok() != Some(self) {
            return Err(Error::new(
                "DESIGN_INPUT_CHANGED",
                format!("file changed during flow: {}", path.display()),
            ));
        }
        Ok(())
    }
}

impl Identity {
    pub fn file(path: &Path, bounds: &ResourceLimits) -> Result<Self> {
        let file = workspace::identify(path, bounds.max_file_bytes)?;
        Ok(Self {
            sha256: file.sha256,
            bytes: file.bytes,
            directory: false,
        })
    }

    pub fn artifact(path: &Path, bounds: &ResourceLimits) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_file() {
            return Self::file(path, bounds);
        }
        if !metadata.is_dir() {
            return Err(Error::new(
                "DESIGN_ARTIFACT",
                format!("unexpected artifact type: {}", path.display()),
            ));
        }
        let mut bytes = 0u64;
        let mut paths = Vec::new();
        visit(path, path, bounds, &mut paths, &mut 0, &mut |_, _| Ok(()))?;
        if paths.is_empty() {
            return Err(Error::new(
                "DESIGN_ARTIFACT",
                format!("empty artifact directory: {}", path.display()),
            ));
        }
        let workers = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, 8)
            .min(paths.len());
        let hashed: Vec<(PathBuf, Identity)> = if workers <= 1 || paths.len() < 4 {
            let mut files = Vec::with_capacity(paths.len());
            for (file_path, relative) in paths {
                let hash = Self::file(&file_path, bounds)?;
                files.push((relative, hash));
            }
            files
        } else {
            let chunk_size = paths.len().div_ceil(workers);
            std::thread::scope(|scope| -> Result<Vec<(PathBuf, Identity)>> {
                let mut handles = Vec::with_capacity(workers);
                for chunk in paths.chunks(chunk_size) {
                    handles.push(scope.spawn(move || -> Result<Vec<(PathBuf, Identity)>> {
                        let mut out = Vec::with_capacity(chunk.len());
                        for (file_path, relative) in chunk {
                            let hash = Self::file(file_path, bounds)?;
                            out.push((relative.clone(), hash));
                        }
                        Ok(out)
                    }));
                }
                let mut files = Vec::with_capacity(paths.len());
                for handle in handles {
                    let chunk = handle.join().map_err(|_| {
                        Error::new("DESIGN_ARTIFACT", "artifact hashing worker panicked")
                    })??;
                    files.extend(chunk);
                }
                Ok(files)
            })?
        };
        for (_, hash) in &hashed {
            bytes = append_bytes(bytes, hash.bytes, bounds)?;
        }
        Ok(Self {
            sha256: key(hashed)?,
            bytes,
            directory: true,
        })
    }
}

pub(super) fn append_bytes(total: u64, size: u64, bounds: &ResourceLimits) -> Result<u64> {
    total
        .checked_add(size)
        .filter(|n| *n <= bounds.max_input_bytes)
        .ok_or_else(|| {
            Error::new(
                "DESIGN_BUDGET",
                "aggregate file bytes exceed the resource limit",
            )
        })
}

fn visit(
    directory: &Path,
    base: &Path,
    bounds: &ResourceLimits,
    files: &mut Vec<(PathBuf, PathBuf)>,
    visited: &mut usize,
    directory_action: &mut impl FnMut(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let relative = directory
        .strip_prefix(base)
        .map_err(|_| Error::new("DESIGN_ARTIFACT", "artifact path escaped its directory"))?;
    if relative.components().count() > 16 {
        return Err(Error::new(
            "DESIGN_BUDGET",
            "workspace artifact nesting exceeds 16",
        ));
    }
    directory_action(directory, relative)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(directory)? {
        entries.push(entry?);
        *visited += 1;
        bounds.records(*visited, "workspace directory entries")?;
    }
    entries.sort_unstable_by_key(|e| e.file_name());
    for e in entries {
        let kind = e.file_type()?;
        if kind.is_file() {
            let path = e.path();
            files.push((path, relative.join(e.file_name())));
            bounds.records(files.len(), "workspace files")?;
        } else if kind.is_dir() {
            visit(&e.path(), base, bounds, files, visited, directory_action)?;
        } else {
            return Err(Error::new(
                "DESIGN_ARTIFACT",
                format!(
                    "workspace contains a link or special file: {}",
                    e.path().display()
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn copy_workspace(
    source: &Path,
    destination: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(Error::new(
            "DESIGN_ARTIFACT",
            "workspace source must be a directory",
        ));
    }
    let mut files = Vec::new();
    visit(
        source,
        source,
        bounds,
        &mut files,
        &mut 0,
        &mut |_, path| {
            fs::create_dir(destination.join(path))?;
            Ok(())
        },
    )?;
    let mut bytes = 0;
    for (from, relative) in files {
        let metadata = fs::symlink_metadata(&from)?;
        if !metadata.is_file() || metadata.len() > bounds.max_file_bytes {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "workspace file is outside resource limits",
            ));
        }
        bytes = append_bytes(bytes, metadata.len(), bounds)?;
        if fs::copy(from, destination.join(relative))? != metadata.len() {
            return Err(Error::new(
                "DESIGN_ARTIFACT",
                "workspace file changed during copy",
            ));
        }
    }
    Ok(())
}

pub(super) fn absolute_output(path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path)?;
    if path.to_str().is_none_or(|s| s.len() > 4096) {
        return Err(Error::new(
            "DESIGN_OUTPUT",
            "output path must be bounded UTF-8",
        ));
    }
    let mut ancestor = path.as_path();
    let mut tail = Vec::new();
    loop {
        match fs::canonicalize(ancestor) {
            Ok(base) if base.is_dir() => {
                return Ok(tail
                    .into_iter()
                    .rev()
                    .fold(base, |base, name| base.join(name)));
            }
            Ok(_) => return Err(Error::new("DESIGN_OUTPUT", "output must be a directory")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = ancestor.file_name().ok_or_else(|| {
                    Error::new("DESIGN_OUTPUT", "cannot resolve output parent directory")
                })?;
                tail.push(name);
                ancestor = ancestor.parent().ok_or_else(|| {
                    Error::new("DESIGN_OUTPUT", "cannot resolve output parent directory")
                })?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub(super) struct Output {
    _lock: File,
}

impl Output {
    pub fn acquire(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        if fs::canonicalize(root)? != root {
            return Err(Error::new(
                "DESIGN_OUTPUT",
                "output directory changed while acquiring the lock",
            ));
        }
        let lock_path = root.join(".design-flow.lock");
        ensure_kind(&lock_path, false)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(lock_path)?;
        FileExt::try_lock_exclusive(&lock)
            .map_err(|e| Error::new("DESIGN_OUTPUT_BUSY", e.to_string()))?;
        let owner = root.join(".design-flow-owner");
        if ensure_kind(&owner, false)? {
            if read_bytes(&owner, 128)? != OWNER {
                return Err(Error::new(
                    "DESIGN_OUTPUT",
                    "unrecognized design flow output directory",
                ));
            }
        } else {
            for name in [
                "steps",
                "artifacts",
                "flow-receipt.json",
                "manufacturability.json",
                "manufacturability.md",
            ] {
                if fs::symlink_metadata(root.join(name)).is_ok() {
                    return Err(Error::new(
                        "DESIGN_OUTPUT",
                        format!("unowned output directory already contains {name}"),
                    ));
                }
            }
            write(&owner, OWNER, 128)?;
        }
        for name in ["steps", "artifacts"] {
            let path = root.join(name);
            if !ensure_kind(&path, true)? {
                fs::create_dir(path)?;
            }
        }
        Ok(Self { _lock: lock })
    }
}

/// Existing symlinks are refused for paths the flow may replace.
pub(super) fn ensure_kind(path: &Path, directory: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(true),
        Ok(_) => Err(Error::new(
            "DESIGN_OUTPUT",
            format!("unexpected file type: {}", path.display()),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn remove_file(path: &Path) -> Result<()> {
    if ensure_kind(path, false)? {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(super) fn write(path: &Path, bytes: &[u8], maximum: u64) -> Result<()> {
    if bytes.len() as u64 > maximum {
        return Err(Error::new(
            "DESIGN_BUDGET",
            format!("output exceeds byte limit: {}", path.display()),
        ));
    }
    ensure_kind(path, false)?;
    let id = WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .ok_or_else(|| Error::new("DESIGN_OUTPUT", "output has no file name"))?;
    let temp = path.with_file_name(format!(
        ".{}-{}-{id}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub(super) fn json(path: &Path, value: &impl Serialize, max: u64) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write(path, &bytes, max)
}
