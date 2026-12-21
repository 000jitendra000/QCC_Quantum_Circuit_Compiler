//! **EXPERIMENTAL / QUARANTINED** qLDPC, CSS GF(2) verification, hypergraph-product,
//! bivariate-bicycle codes, and PCS / lifted-surgery accounting (`ADR-0015`, `V4-S08.P132`).
//!
//! # Stability Quarantine Notice
//!
//! This module is gated strictly behind the opt-in Cargo feature `experimental-qldpc`
//! (**OFF by default**). Its APIs, data structures, and analytical estimators are explicitly
//! **excluded from QCC `v1.0.0` stability guarantees** and never affect root `qcc` or the
//! default `qcc-ftqc` build.

pub mod constructions;
pub mod css;
pub mod surgery;

pub use constructions::{
    bb_144_12_12_gross, bb_72_12_6, bivariate_bicycle_code, hypergraph_product,
    planar_surface_9_1_3, repetition_parity_check, steane_7_1_3,
};
pub use css::{BinaryMatrix, CssCode, CssCodeSummary};
pub use surgery::{estimate_qldpc_pcs_surgery, QldpcSurgeryConfig, QldpcSurgeryReport};

/// Human-readable quarantine banner embedded in serialized experimental reports.
pub const QUARANTINE_NOTICE: &str =
    "EXPERIMENTAL (feature = experimental-qldpc): quarantined from v1.0.0 stability guarantees.";
