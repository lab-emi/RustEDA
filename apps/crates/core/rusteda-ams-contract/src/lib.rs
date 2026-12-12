// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Tool-neutral electrical, physical and synchronization contracts.
#![deny(unsafe_code)]

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

mod design;
mod physical;
mod sync;

pub use design::*;
pub use physical::*;
pub use sync::*;

/// Compact UTF-8 JSON with recursively sorted keys. Array order is significant.
pub fn canonical_json(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut json = serde_json::to_value(value)?;
    json.sort_all_objects();
    serde_json::to_vec(&json)
}

pub fn canonical_sha256(value: &impl Serialize) -> serde_json::Result<String> {
    Ok(format!(
        "sha256:{:x}",
        Sha256::digest(canonical_json(value)?)
    ))
}

fn schema<'de, D: Deserializer<'de>>(de: D, expected: &str) -> Result<String, D::Error> {
    let value = String::deserialize(de)?;
    if value != expected {
        return Err(serde::de::Error::custom(format!("expected {expected}")));
    }
    Ok(value)
}

#[cfg(test)]
mod tests;
