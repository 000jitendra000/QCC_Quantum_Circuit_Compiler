//! Cargo integration test target for the integrated compilation pipeline (Phase 59).

#[path = "compiler/end_to_end.rs"]
mod end_to_end;

#[path = "compiler/manifest.rs"]
mod manifest;

#[path = "compiler/pass_diagnostic.rs"]
mod pass_diagnostic;

#[path = "compiler/pass_instrumentation.rs"]
mod pass_instrumentation;

#[path = "compiler/qft_showcase.rs"]
mod qft_showcase;

#[path = "compiler/acceptance.rs"]
mod acceptance;

#[path = "compiler/post_kak_scoring.rs"]
mod post_kak_scoring;

#[path = "compiler/o3_nonlocal.rs"]
mod o3_nonlocal;

#[path = "compiler/sprint1_v1_1_regressions.rs"]
mod sprint1_v1_1_regressions;

#[path = "compiler/sprint2_v1_1_routing.rs"]
mod sprint2_v1_1_routing;

#[path = "compiler/sprint3_v1_1_perf.rs"]
mod sprint3_v1_1_perf;

#[path = "compiler/sprint4_v1_1_calibration.rs"]
mod sprint4_v1_1_calibration;

#[path = "compiler/multi_vendor_targets.rs"]
mod multi_vendor_targets;

#[path = "compiler/dynamic_phase_d1.rs"]
mod dynamic_phase_d1;

#[path = "compiler/dynamic_phase_d2.rs"]
mod dynamic_phase_d2;

#[path = "compiler/barrier_passthrough.rs"]
mod barrier_passthrough;
