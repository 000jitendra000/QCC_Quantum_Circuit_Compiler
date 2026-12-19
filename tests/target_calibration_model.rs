//! Integration test runner for Phase 98 (`V4-S03.P098`):
//! `MetricValue` provenance, sparse pairwise `zz_crosstalk_hz`, fail-closed validation,
//! and strict `None`/`Absent` preservation on uncalibrated targets.

#[path = "target/calibration_model.rs"]
mod calibration_model;
