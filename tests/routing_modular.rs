//! Phase 117 (`V4-S06.P117`) integration test root for modular slicing, exact Hungarian
//! assignment, and `HQA` / Latency-Aware multi-core partitioning (`ADR-0013`).

#[path = "routing/modular_co_routing.rs"]
mod modular_co_routing;
#[path = "routing/modular_hqa.rs"]
mod modular_hqa;
