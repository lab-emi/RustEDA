// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Publish a complete solve under a per-key lock. The manifest is the commit point.
#![forbid(unsafe_code)]

use super::{
    Error, Path, Result, RfEmRegionBinding, RfPartitionDoc, Value, detect_vf_subckt, fs, json,
    tier_flag,
};
use sha2::{Digest, Sha256};

pub(super) fn sha256_bytes(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

pub(super) fn sha256_file(path: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut digest)?;
    Ok(format!("sha256:{:x}", digest.finalize()))
}

/// Computes a deterministic content-addressed cache key for an EM region solve.
pub fn compute_em_cache_key(
    gds_sha: &str,
    ports_sha: &str,
    partition: &RfPartitionDoc,
    region: &RfEmRegionBinding,
    include_dummy_fill: bool,
    solver_sha: &str,
    solver_version: &str,
) -> String {
    let payload = json!({
        "gds_sha": gds_sha,
        "ports_sha": ports_sha,
        "pdk": partition.pdk,
        "pdk_snapshot": partition.pdk_snapshot_sha256,
        "top": partition.top_cell,
        "cell": region.cell_name,
        "solver_sha256": solver_sha,
        "solver_version": solver_version,
        "tier": tier_flag(region.tier),
        "f_start_ghz": region.f_start_ghz,
        "f_stop_ghz": region.f_stop_ghz,
        "points": region.points,
        "afs": region.afs,
        "include_dc": region.include_dc,
        "fill_policy": region.fill_policy,
        "include_dummy_fill": include_dummy_fill,
    });
    sha256_bytes(payload.to_string().as_bytes())
        .trim_start_matches("sha256:")
        .to_owned()
}

const MANIFEST: &str = "manifest.json";

fn manifest(dir: &Path, key: &str, names: &[&str]) -> Result<Value> {
    let mut files = json!({});
    for &name in names {
        let path = dir.join(name);
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(Error::new(
                "RF_EM_MODEL",
                format!("empty or invalid {name}"),
            ));
        }
        files[name] = json!({"bytes":meta.len(), "sha256":sha256_file(&path)?});
    }
    Ok(json!({"schema":"rusteda.em-cache.v1", "key":key, "files":files}))
}

fn hit(entry: &Path, key: &str, names: &[&str]) -> Result<bool> {
    let file = entry.join(MANIFEST);
    let meta = fs::symlink_metadata(&file)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Ok(false);
    }
    let stored: Value = serde_json::from_slice(&fs::read(file)?)?;
    Ok(stored == manifest(entry, key, names)?)
}

pub(super) fn get_or_solve(
    entry: &Path,
    key: &str,
    nports: usize,
    solve: impl FnOnce(&Path) -> Result<()>,
) -> Result<bool> {
    let model = format!("model.s{nports}p");
    let names = [model.as_str(), "macro.sp", "overlay.json"];
    fs::create_dir_all(entry)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(entry.join(".lock"))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    if matches!(hit(entry, key, &names), Ok(true)) {
        return Ok(true);
    }

    // Never let an interrupted solve supply files for a later attempt.
    let pending = entry.join(".pending");
    if pending.try_exists()? {
        fs::remove_dir_all(&pending)?;
    }
    fs::create_dir(&pending)?;
    let result = (|| {
        solve(&pending)?;
        let hashes = manifest(&pending, key, &names)?;
        let vf = fs::read_to_string(pending.join("macro.sp"))?;
        if !detect_vf_subckt(&vf).is_some_and(|(_, pins)| pins == nports || pins == nports + 1)
            || !vf.lines().any(|line| {
                line.split_whitespace()
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(".ends"))
            })
        {
            return Err(Error::new(
                "RF_EM_MODEL",
                "missing or incomplete VF subcircuit",
            ));
        }
        let overlay: Value = serde_json::from_slice(&fs::read(pending.join("overlay.json"))?)?;
        if !overlay.is_object() {
            return Err(Error::new("RF_EM_MODEL", "invalid solver overlay"));
        }
        // RustEMS emits a Touchstone option line followed by frequency and
        // N*N complex values per sample. Rows may wrap over several lines.
        let text = fs::read_to_string(pending.join(&model))?;
        let mut header = false;
        let mut values = 0usize;
        for line in text.lines() {
            let data = line.split('!').next().unwrap_or_default().trim();
            if data.starts_with('#') {
                header = true;
                continue;
            }
            for field in data.split_whitespace() {
                if !field.parse::<f64>().is_ok_and(f64::is_finite) {
                    return Err(Error::new("RF_EM_MODEL", "invalid Touchstone data"));
                }
                values += 1;
            }
        }
        if !header || values == 0 || !values.is_multiple_of(1 + 2 * nports * nports) {
            return Err(Error::new("RF_EM_MODEL", "incomplete Touchstone model"));
        }
        fs::write(pending.join(MANIFEST), serde_json::to_vec(&hashes)?)?;
        for name in names.into_iter().chain([MANIFEST]) {
            fs::rename(pending.join(name), entry.join(name))?;
        }
        Ok(false)
    })();
    let cleanup = fs::remove_dir_all(&pending);
    let hit = result?;
    cleanup?;
    Ok(hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_or_incomplete_solve_cannot_seed_a_hit() {
        let cache = tempfile::tempdir().unwrap();
        let entry = cache.path();
        let partial = |dir: &Path| -> Result<()> {
            fs::write(dir.join("model.s1p"), "# GHz S RI R 50\n1 0 0\n")?;
            fs::write(
                dir.join("macro.sp"),
                ".subckt a p gnd\nR p gnd 1\n.ends a\n",
            )?;
            Ok(())
        };
        let pending = entry.join(".pending");
        fs::create_dir(&pending).unwrap();
        fs::write(pending.join("overlay.json"), "{}").unwrap();
        assert!(get_or_solve(entry, "key", 1, partial).is_err());
        assert!(!entry.join(MANIFEST).exists());
        assert!(!pending.exists());

        for invalid in ["", "# GHz S RI R 50\n1 0", "# GHz S RI R 50\n1 NaN 0"] {
            let err = get_or_solve(entry, "key", 1, |dir| {
                partial(dir)?;
                fs::write(dir.join("overlay.json"), "{}")?;
                fs::write(dir.join("model.s1p"), invalid)?;
                Ok(())
            })
            .unwrap_err();
            assert_eq!(err.code, "RF_EM_MODEL");
            assert!(!entry.join(MANIFEST).exists());
            assert!(!entry.join("model.s1p").exists());
        }
    }
}
