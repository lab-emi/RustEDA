// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Tool-neutral RFIC, EM port, Layout+EM partition, sweep/load-pull, and PCell-Jacobian
//! contracts shared across `RustSchem`, `RustLayout`, `RustEMS`, `RustSpice`, `RustRCX`, and
//! `rusteda-flow`.
//!
//! This crate intentionally carries zero simulator, UI, or GPU dependencies.
#![deny(unsafe_code)]

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

mod em_port;
mod jacobian;
mod partition;
mod sweep;

pub use em_port::*;
pub use jacobian::*;
pub use partition::*;
pub use sweep::*;

/// Compact UTF-8 JSON with recursively sorted object keys. Array order is significant.
pub fn canonical_json(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut json = serde_json::to_value(value)?;
    json.sort_all_objects();
    serde_json::to_vec(&json)
}

/// Canonical `sha256:<hex>` digest over [`canonical_json`].
pub fn canonical_sha256(value: &impl Serialize) -> serde_json::Result<String> {
    Ok(format!(
        "sha256:{:x}",
        Sha256::digest(canonical_json(value)?)
    ))
}

fn deserialize_schema<'de, D: Deserializer<'de>>(
    de: D,
    expected: &str,
) -> Result<String, D::Error> {
    let value = String::deserialize(de)?;
    if value != expected {
        return Err(serde::de::Error::custom(format!(
            "expected schema `{expected}`, got `{value}`"
        )));
    }
    Ok(value)
}

/// Finite complex impedance `[re, im]` in ohms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComplexOhm(pub [f64; 2]);

impl ComplexOhm {
    pub const FIFTY: Self = Self([50.0, 0.0]);

    pub const fn new(re: f64, im: f64) -> Self {
        Self([re, im])
    }

    pub const fn re(self) -> f64 {
        self.0[0]
    }

    pub const fn im(self) -> f64 {
        self.0[1]
    }

    pub fn is_valid_port_z0(self) -> bool {
        self.0[0].is_finite() && self.0[1].is_finite() && self.0[0] > 0.0
    }
}

impl Default for ComplexOhm {
    fn default() -> Self {
        Self::FIFTY
    }
}

/// Finite complex reflection coefficient `[re, im]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComplexGamma(pub [f64; 2]);

impl ComplexGamma {
    pub const ZERO: Self = Self([0.0, 0.0]);

    pub const fn new(re: f64, im: f64) -> Self {
        Self([re, im])
    }

    pub const fn re(self) -> f64 {
        self.0[0]
    }

    pub const fn im(self) -> f64 {
        self.0[1]
    }

    pub fn is_passive(self) -> bool {
        let [r, i] = self.0;
        r.is_finite() && i.is_finite() && (r * r + i * i) <= 1.0 + 1.0e-12
    }
}

impl Default for ComplexGamma {
    fn default() -> Self {
        Self::ZERO
    }
}

#[cfg(test)]
mod tests;
