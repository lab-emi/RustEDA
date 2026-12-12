// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Dedicated in-process mixed-signal co-simulation worker (`rusteda-ams`) coupling
//! persistent `RustSpice::TransientSession` and `RustSim::DigitalSession` over a
//! conservative 1 fs integer master clock.

#![deny(unsafe_code)]

pub mod bridges;
pub mod config;
mod crossing;
pub mod dataset;
mod loader;
pub mod scheduler;

pub use bridges::{BridgeDiagnostic, BridgeEvent};
pub use config::{
    AMS_RUN_SCHEMA, AmsError, AmsRunConfig, AnalogConfig, BridgeKindSpec, BridgeSpec, ClockSpec,
    DigitalConfig, PowerDomainConfig, RunOverrides, StimulusEvent, UnknownDriveMode,
};
pub use dataset::{CoSimStats, DigitalTraceDoc, MIXED_DATASET_SCHEMA, MixedDatasetDoc};
pub use scheduler::{AmsRunOutput, run_cosim};
